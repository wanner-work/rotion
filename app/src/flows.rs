//! Event application and the app's flows: drains (poll), job results,
//! navigation, the write path and sidebar actions.

use crate::state::{AppEvent, AppState, Phase};
use crate::tabs::{Entry, Location};
use notion_api::bodies::SyncRecordRequest;
use rustc_hash::FxHashSet;
use rune::Tx;
use serde_json::Value;

/// Toast lifetime in seconds.
pub(crate) const TOAST_SECS: f64 = 4.0;

impl AppState {
    // ==================================================================
    // Drains, called from poll.
    // ==================================================================

    /// Worker-to-UI events: login results, startup data.
    pub fn drain_events(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        let Some(events) = self.events.clone() else {
            return false;
        };
        while let Ok(event) = events.try_recv() {
            changed = true;
            match event {
                AppEvent::UploadDone { client, space, block, result } => {
                    if !self.sync.client.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(c, &client))
                        || self.edit_context().space_id != space || self.read_only() { continue; }
                    if !self.records.block(&block).is_some_and(|b| b.alive()) { continue; }
                    match result {
                        Ok((source, kind, size)) => {
                            if kind == "cover" {
                                let ctx = self.edit_context();
                                let action = notion_model::actions::set_uploaded_cover(&self.records, &ctx, &block, &source);
                                crate::covers::commit_cover(self, &block, action, tx);
                            } else {
                                let action = notion_model::actions::finish_attachment(&self.records, &self.edit_context(), &block, &source, &kind, size);
                                match action {
                                    Ok(action) => {
                                        if let Err(e) = self.apply_action(&action, tx) { self.error("Upload", e.to_string(), tx); }
                                        self.blocks_changed(&[block.clone()]);
                                    }
                                    Err(e) => self.error("Upload", e.to_string(), tx),
                                }
                            }
                        }
                        Err(e) => {
                            self.attachment_failed(&block, tx);
                            self.error("Upload", e, tx);
                        }
                    }
                }
                AppEvent::LoginDone(Ok(session)) => {
                    self.begin_with_session(session, tx);
                }
                AppEvent::SessionRestored(session) => {
                    // The keychain worker loads the store next (StartupLoaded).
                    self.session = Some(session);
                }
                AppEvent::LoginDone(Err(err)) => {
                    self.onboarding.busy = false;
                    self.onboarding.error = Some(match err {
                        notion_api::LoginError::Canceled => "Login canceled".to_owned(),
                        notion_api::LoginError::Failed(e) => format!("Login failed: {e}"),
                        _ => "Login failed".to_owned(),
                    });
                    tx.instant();
                }
                AppEvent::StartupLoaded(data) => {
                    self.finish_startup(*data, tx);
                }
                AppEvent::StartupFailed(message) => {
                    self.phase = Phase::Onboarding;
                    self.onboarding.busy = false;
                    self.onboarding.error = Some(message);
                    tx.instant();
                }
                AppEvent::NoSession => {
                    if self.phase == Phase::Launching {
                        self.phase = Phase::Onboarding;
                        tx.instant();
                    }
                }
            }
        }
        changed
    }

    /// Write pump events: acks, failures, pending counts.
    pub fn drain_pump(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        let events: Vec<crate::sync::PumpEvent> = {
            let Some(pump) = self.sync.pump() else {
                return false;
            };
            let mut batch = Vec::new();
            while let Ok(event) = pump.events().try_recv() {
                batch.push(event);
            }
            batch
        };
        for event in events {
            changed = true;
            let now = tx.clock();
            match event {
                crate::sync::PumpEvent::Queued => {}
                crate::sync::PumpEvent::Acked { count, ids, affected, space_id } => {
                    self.last_synced_at = Some(std::time::SystemTime::now());
                    for id in ids { self.pending_writes.remove(&id); self.sidebar.dnd.pending.remove(&id); }
                    let acked_at = std::time::Instant::now();
                    self.awaiting_refresh.extend(affected.iter().map(|pointer| (pointer.clone(), acked_at)));
                    // Once durable writes settle, saved server sort and filters are authoritative.
                    let dirty_views: Vec<_> = self.db.iter().filter(|(_, d)| d.optimistic).filter_map(|(block, d)| {
                        let pending = self.pending_writes.values().any(|p| p.iter().any(|(table, id)| table == "block" && d.rows.contains(id)));
                        if pending { return None; }
                        crate::db::view_ids(&self.records, block).get(d.view_index).map(|view| (block.clone(), view.clone()))
                    }).collect();
                    for (block, view) in dirty_views { self.start_db_query(&block, &view); }

                    if let Some(space_id) = space_id {
                        let requests: Vec<_> = affected.iter().map(|(table, id)| SyncRecordRequest::new(table, id, Some(space_id.clone()), -1)).collect();
                        if !requests.is_empty() { self.sync.submit_ack_refresh(space_id, requests); }
                    }
                    let effects = self.wq.step(crate::sync::WqEvent::Acked { count });
                    changed |= apply_wq_effects(self, effects, now);
                    self.resume_uploads(&[], tx);
                }
                crate::sync::PumpEvent::Failed {
                    count,
                    retryable,
                    unauthorized,
                    rate_limited,
                    rejection,
                    ids,
                    affected,
                } => {
                    if let Some(message) = rejection {
                        crate::sidebar_dnd::rollback(self, &ids);
                        let page = self.current_page().map(str::to_owned);
                        let inputs = self.tabs.active_tab().map(|t| t.editor.input_log()).unwrap_or_default();
                        crate::diagnostics::record(
                            "write_rejected",
                            &message,
                            page.as_deref(),
                            inputs,
                            serde_json::json!({ "transactions": ids, "affected": affected }),
                        );
                        for id in ids { self.pending_writes.remove(&id); }
                        for pointer in &affected { self.awaiting_refresh.remove(pointer); }
                        // The local copies still hold the rejected change: take Notion's copy.
                        self.force_refresh.extend(affected.iter().cloned());
                        self.resync_records(&affected, tx);
                        self.resume_uploads(&affected, tx);
                        if self.wq.is_offline() { self.wq.state = crate::sync::WqState::Online; }
                        self.wq.pending = self.wq.pending.saturating_sub(count);
                        self.error_at("Sync", message, now);
                        continue;
                    }
                    if rate_limited {
                        let effects = self.wq.step(crate::sync::WqEvent::RateLimited { now });
                        changed |= apply_wq_effects(self, effects, now);
                        continue;
                    }
                    if !retryable && !unauthorized {
                        let effects = self.wq.step(crate::sync::WqEvent::Stuck);
                        changed |= apply_wq_effects(self, effects, now);
                        continue;
                    }
                    let effects = self.wq.step(crate::sync::WqEvent::Failed {
                        count,
                        retryable,
                        unauthorized,
                        now,
                    });
                    changed |= apply_wq_effects(self, effects, now);
                }
            }
        }
        changed
    }

    /// ApiWorker results.
    pub fn drain_worker(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        let batch: Vec<notion_api::WorkerResult> = {
            let Some(results) = self.sync.results() else {
                return false;
            };
            let mut batch = Vec::new();
            while let Ok(result) = results.try_recv() {
                batch.push(result);
            }
            batch
        };
        for result in batch {
            let Some(kind) = self.sync.take_kind(result.id) else {
                continue;
            };
            changed = true;
            self.apply_job(kind, result.result, tx);
        }
        changed
    }

    /// Remote quick-find results (debounced via rune Latest).
    pub fn drain_quick_find(&mut self, _tx: &mut Tx) -> bool {
        let Some((query, response)) = self.quick_find.remote.take() else {
            return false;
        };
        if !self.quick_find.open {
            return false;
        }
        if response.is_null() {
            return true;
        }
        self.merge_records(&response);
        let remote = crate::quick_find::parse_remote(self, &response);
        let local = crate::quick_find::local_hits(self, &query);
        self.quick_find.mix_hits(local, remote);
        true
    }

    /// Editor effects from the active tab's editor.
    pub fn drain_editor_effects(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        let (effects, activity) = match self.tabs.active_tab_mut() {
            Some(tab) => (tab.editor.drain_effects(), tab.editor.drain_activity()),
            None => (Vec::new(), Vec::new()),
        };
        for what in activity {
            crate::activity::log(what);
        }
        // Commits first: an effect after a structural edit (/page opens the new page) must see
        // the creation already queued, or the page is loaded from Notion before it exists there
        // ("Could not load page: http 404").
        let mut effects = effects;
        effects.sort_by_key(|effect| !matches!(effect, notion_editor::EditorEffect::Commit { .. }));
        for effect in effects {
            changed = true;
            use notion_editor::EditorEffect::*;
            match effect {
                Commit {
                    transactions,
                    flush_now,
                } => {
                    crate::diagnostics::note_commit(&transactions);
                    self.commit_transactions(&transactions, flush_now);
                    if flush_now {
                        tx.instant();
                    }
                }
                OpenPage { page_id, new_tab, background } => {
                    if background {
                        self.open_location_background(Location::Page(page_id), tx);
                    } else {
                        self.open_location(Location::Page(page_id), new_tab, tx);
                    }
                }
                OpenUrl(url) => {
                    crate::activity::log("Opened a link");
                    let _ = tx.open_url(&url);
                }
                SetToggle { block_id, open } => {
                    crate::activity::log(format!("{} toggle {}", if open { "Opened" } else { "Closed" }, crate::activity::short(&block_id)));
                    self.set_toggle(&block_id, open);
                    // Toggles open and close without animation.
                    tx.instant();
                }
                SearchMentions { req, query } => {
                    crate::activity::log("Searched pages to mention");
                    self.sync.submit_search(&query, Some(req));
                }
                OpenImage { block_id } => {
                    crate::activity::log(format!("Opened image {}", crate::activity::short(&block_id)));
                    self.open_image(&block_id, tx);
                }
                OpenFile { block_id } => {
                    crate::activity::log(format!("Opened file {}", crate::activity::short(&block_id)));
                    self.open_file(&block_id, tx);
                }
                UploadImage { block_id, path } => self.upload_attachment(block_id, path, tx),
                UploadCover { page_id, path } => self.upload_cover(page_id, path, tx),
                Toast(message) => {
                    // Editor toasts report a command that could not run: keep a record.
                    let page = self.current_page().map(str::to_owned);
                    let inputs = self.tabs.active_tab().map(|t| t.editor.input_log()).unwrap_or_default();
                    crate::diagnostics::record("editor_error", &message, page.as_deref(), inputs, serde_json::Value::Null);
                    self.error("Editor", message, tx);
                }
            }
        }
        changed
    }

    /// Refreshes the flattened block list of the active page when the
    /// records, the page or the toggles changed since the last refresh.
    pub fn refresh_flattened(&mut self) -> bool {
        let key = (
            rune::Tracked::version(&self.records),
            self.current_page().map(str::to_owned),
            self.toggles_version,
        );
        if key == self.flattened_key {
            return false;
        }
        self.flattened_key = key;
        self.flattened = crate::page_host::flattened_blocks(self);
        true
    }

    /// Timers: the open page's ~5 s poll, toast expiry, write retries.
    pub fn advance_timers(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        // Toast expiry.
        if let Some(due) = self.toasts.advance(now) {
            changed = true;
            tx.wake_at(due);
        }
        // Write-queue retry.
        if let Some((attempt, due)) = self.wq.scheduled()
            && now >= due
        {
            let effects = self
                .wq
                .step(crate::sync::WqEvent::RetryDue { attempt, now });
            changed |= apply_wq_effects(self, effects, now);
        }
        if let Some((_, due)) = self.wq.scheduled() {
            tx.wake_at(due);
        }
        // Open-page poll (only while online and signed in).
        if self.phase == Phase::Ready
            && self.sync.is_ready()
            && self.wq.is_online()
            && !self.wq.needs_login()
            && !self.sync.page_poll_busy
            && now >= self.sync.page_poll_due
        {
            if let Some(requests) = self.open_page_requests() {
                self.sync.page_poll_busy = true;
                self.sync.submit_sync_records(requests);
                self.sync.page_poll_round = self.sync.page_poll_round.wrapping_add(1);
                changed = true;
            }
            // Shown databases re-query their rows every PAGE_REVALIDATE_SECS.
            self.revalidate_dbs();
            self.sync.page_poll_due = now + crate::sync::PAGE_POLL_INTERVAL;
            tx.wake_at(self.sync.page_poll_due);
        } else if self.sync.is_ready() {
            tx.wake_at(self.sync.page_poll_due.max(now));
        }
        changed
    }

    // ==================================================================
    // Job results.
    // ==================================================================

    pub(crate) fn apply_job(
        &mut self,
        kind: crate::sync::JobKind,
        result: Result<Value, notion_api::Error>,
        tx: &mut Tx,
    ) -> bool {
        let value = match result {
            Ok(value) => value,
            Err(err) => {
                if let crate::sync::JobKind::LoadPage(id) = &kind {
                    self.page_errors
                        .insert(id.clone(), format!("Could not load page: {err}"));
                }
                if let crate::sync::JobKind::SidebarRecords(ids) = &kind {
                    if let Some(space_id) = self.active_space.as_deref() {
                        for (table, id) in ids {
                            self.sidebar_requested
                                .remove(&format!("{space_id}:{table}:{id}"));
                        }
                    }
                }
                if let crate::sync::JobKind::RebuildPage(id) = &kind {
                    let id = id.clone();
                    self.rebuild_page_done(&id, None, tx);
                }
                if let crate::sync::JobKind::QueryDb { block_id, .. } = &kind {
                    self.page_errors
                        .insert(block_id.clone(), format!("Could not load database: {err}"));
                    if let Some(state) = self.db.get_mut(block_id) {
                        state.loading = false;
                        state.loading_more = false;
                    }
                }
                // Never let a failed poll block the next one.
                self.sync.page_poll_busy = false;
                match err {
                    notion_api::Error::Unauthorized => {
                        self.unauthorized(tx);
                    }
                    notion_api::Error::Network(_) | notion_api::Error::RateLimited => {
                        // Silent: the next poll or retry covers it.
                    }
                    other => {
                        let label = match &kind {
                            crate::sync::JobKind::LoadPage(_) => "Could not load page",
                            crate::sync::JobKind::QueryDb { .. } => "Could not load database",
                            crate::sync::JobKind::Search { .. } => "Search failed",
                            crate::sync::JobKind::SpacesInitial => "Could not load workspaces",
                            _ => "Request failed",
                        };
                        let message = format!("{label}: {other}");
                        self.error("Loading", message, tx);
                        log::warn!("job failed: {kind:?}: {other}");
                    }
                }
                return true;
            }
        };
        match kind {
            crate::sync::JobKind::SpacesInitial => {
                let merged = self.merge_records(&value);
                if self.refresh_spaces() {
                    self.open_current_page(tx);
                }
                self.fetch_missing_sidebar_records();
                for (space, view) in crate::session::missing_spaces(
                    &self.records,
                    self.user_id().unwrap_or_default(),
                ) {
                    self.sync.submit_missing_space(space, view);
                }
                if let Some(space_id) = self.active_space.clone() {
                    self.sync.submit_sidebar_sections(&space_id);
                }
                self.ensure_first_page(tx);
                merged > 0
            }
            crate::sync::JobKind::MissingSpace => {
                let merged = self.merge_records(&value);
                if self.refresh_spaces() {
                    self.open_current_page(tx);
                }
                self.fetch_missing_sidebar_records();
                self.ensure_first_page(tx);
                merged > 0
            }
            crate::sync::JobKind::JoinedTeams(space_id) => {
                self.merge_records(&value);
                let teams: Vec<_> = value["teams"].as_array().into_iter().flatten()
                    .filter(|team| team["type"] == "Joined")
                    .filter_map(|team| team["id"].as_str().map(str::to_owned))
                    .collect();
                let active = self.active_space.as_ref() == Some(&space_id);
                if active && let [team] = teams.as_slice() {
                    self.sidebar.expanded.insert(team.clone());
                }
                self.sidebar.discovered_teams.insert(space_id, teams);
                if active {
                    self.fetch_missing_sidebar_records();
                    self.ensure_first_page(tx);
                }
                true
            }
            crate::sync::JobKind::SidebarSections | crate::sync::JobKind::SidebarRecords(_) => {
                let own = self.own_echoes();
                let (merged, blocks) = self.merge_records_changed(&value);
                self.blocks_changed(&blocks);
                self.note_remote_update(&blocks, &own);
                if let Some(page_id) = self.current_page().map(str::to_owned) {
                    self.ensure_page_property_records(&page_id);
                    if merged > 0 {
                        // Synced originals arrive here level by level; show them and fetch the next.
                        self.ensure_inline_dbs(&page_id);
                        self.notify_editor_records_changed();
                    }
                }
                // The page record may have arrived here before its loadPageChunk answer:
                // a database page must still show its database view.
                if self.resolve_active_location() {
                    self.open_current_page(tx);
                }
                if merged > 0 {
                    self.ensure_visible_db_value_records();
                }
                self.fetch_missing_sidebar_records();
                // The private placeholder can arrive after the joined teams.
                if self.current_page().is_some_and(|id| blocks.iter().any(|block| block == id)) {
                    self.ensure_first_page(tx);
                }
                merged > 0
            }
            crate::sync::JobKind::RebuildPage(page_id) => {
                self.page_errors.remove(&page_id);
                self.rebuild_page_done(&page_id, Some(&value), tx);
                true
            }
            crate::sync::JobKind::LoadPage(page_id) => {
                self.page_errors.remove(&page_id);
                // A first load is not an update: only a page already on screen pulses.
                let own = (!crate::sidebar_tree::needs_fetch(&self.records, &page_id)).then(|| self.own_echoes());
                let (merged, blocks) = self.merge_records_changed(&value);
                self.blocks_changed(&blocks);
                if let Some(own) = own {
                    self.note_remote_update(&blocks, &own);
                }
                self.ensure_page_property_records(&page_id);
                if self.records.get("block", &page_id).is_none() {
                    self.page_errors
                        .insert(page_id.clone(), "Page not found or unavailable".into());
                }
                if merged > 0 && self.current_page() == Some(page_id.as_str()) {
                    self.notify_editor_records_changed();
                }
                if self.current_page() == Some(page_id.as_str()) {
                    self.ensure_inline_dbs(&page_id);
                }
                self.fetch_missing_sidebar_records();
                // A tab opened before this page record was cached may still point at a
                // Page; once the record says it is a database, switch it to the DB view.
                self.resolve_active_location();
                // A database tab whose block just loaded can mount now.
                if let Some(Location::Db(block_id)) = self.active_location()
                    && block_id == page_id
                    && !self.db.contains_key(&block_id)
                {
                    self.begin_db_block(&block_id);
                }
                true
            }
            crate::sync::JobKind::SyncRecords(_) => {
                self.sync.page_poll_busy = false;
                self.last_synced_at = Some(std::time::SystemTime::now());
                let own = self.own_echoes();
                let (merged, blocks) = self.merge_records_changed(&value);
                self.blocks_changed(&blocks);
                self.note_remote_update(&blocks, &own);
                if merged > 0 {
                    self.notify_editor_records_changed();
                    // Blocks added in Notion while the page is open: fetch the new ids.
                    if let Some(page_id) = self.current_page().map(str::to_owned) {
                        self.ensure_inline_dbs(&page_id);
                    }
                    self.ensure_visible_db_value_records();
                }
                if self.resolve_active_location() {
                    self.open_current_page(tx);
                }
                true
            }
            crate::sync::JobKind::Search { query, mention_req } => {
                let merged = self.merge_records(&value);
                if let Some(req) = mention_req {
                    let results = parse_mention_results(&value);
                    // The search may have come from the second window's editor.
                    crate::windows::mention_results(req, results.clone());
                    if let Some(tab) = self.tabs.active_tab_mut() {
                        tab.editor.set_mention_results(req, results);
                    }
                    return merged > 0;
                }
                let remote = crate::quick_find::parse_remote(self, &value);
                let local = crate::quick_find::local_hits(self, &query);
                self.quick_find.mix_hits(local, remote);
                true
            }
            crate::sync::JobKind::QueryDb { block_id, view_id: queried_view } => {
                self.page_errors.remove(&block_id);
                let merged = self.merge_records(&value);
                let parsed = crate::db::results::parse(&value);
                let mut rows = parsed.rows.clone();
                let has_rows = !rows.is_empty() || !parsed.groups.is_empty();
                if let Some(state) = self.db.get_mut(&block_id) {
                    let view_id = crate::db::view_ids(&self.records, &block_id).get(state.view_index).cloned().unwrap_or_default();
                    // A late answer for a view the user already left must not replace its rows.
                    if view_id != queried_view {
                        return merged > 0;
                    }
                    state.has_more = parsed.has_more;
                    state.loading_more = false;
                    if state.groups != parsed.groups { state.groups = parsed.groups; }
                    state.grouped = parsed.grouped;
                    let compiled = &value["compiledRequest"];
                    if compiled["loader"].is_object() {
                        let limit = parsed.limit;
                        // The initial load reports the view's own limit: the "Load more" step.
                        if state.limit == 0 && limit > 0 { state.page_size = limit; }
                        state.compiled = Some(compiled.clone());
                    }
                    let changed = state.rows != rows;
                    let pending = self.pending_writes.values().any(|p| p.iter().any(|(table, id)| table == "block" && state.rows.contains(id)));
                    if pending && state.optimistic {
                        for id in &state.rows { if !rows.contains(id) { rows.push(id.clone()); } }
                    }
                    state.rows = rows.clone();
                    state.optimistic = pending;
                    state.loading = false;
                    if changed || !self.db_rows_cache.contains_key(&format!("{block_id}:{view_id}")) {
                        self.remember_db_rows(&block_id, &view_id, rows);
                    }
                }
                self.ensure_db_value_records(&block_id);
                self.ensure_feed_content(&block_id);
                merged > 0 || has_rows
            }
        }
    }

    /// 401/403 anywhere: the session is gone. Back to onboarding; queue and
    /// store stay untouched (spec 3.5).
    fn unauthorized(&mut self, tx: &mut Tx) -> bool {
        if self.phase == Phase::Onboarding {
            return false;
        }
        self.phase = Phase::Onboarding;
        self.onboarding.busy = false;
        self.onboarding.error = None;
        self.onboarding_note =
            Some("Session expired - log in again. Pending changes are kept.".to_owned());
        self.wq.state = crate::sync::WqState::NeedsLogin;
        self.sync.disconnect();
        tx.instant();
        true
    }

    // ==================================================================
    // Navigation.
    // ==================================================================

    /// Fetch missing records that are actually visible in the active sidebar.
    fn fetch_missing_sidebar_records(&mut self) {
        let Some(space_id) = self.active_space.clone() else {
            return;
        };
        let Some(view) = self
            .active_space_view_id()
            .and_then(|id| self.records.space_view(id))
        else {
            return;
        };
        let mut missing = Vec::new();
        if view.joined_teams().next().is_none()
            && !self.sidebar.discovered_teams.contains_key(&space_id)
            && self.records.get("space", &space_id).is_some_and(|s| s.value["settings"]["is_teams_enabled"] == true)
        {
            self.sync.submit_joined_teams(&space_id);
        }
        // Teamspaces are renamed or get a new icon in Notion while the cache keeps
        // the old record. Ask with the cached version once per session, like a page refresh.
        for team in self.sidebar.teams(view) {
            let version = team_record_version(&self.records, team);
            missing.push(("team", team.to_owned(), version));
        }
        for kind in [
            crate::sidebar_tree::SectionKind::Favorites,
            crate::sidebar_tree::SectionKind::Private,
            crate::sidebar_tree::SectionKind::Teamspaces,
        ] {
            for row in
                crate::sidebar_tree::section_rows(&self.records, kind, Some(&view), &self.sidebar)
            {
                if !row.is_team && self.records.block(&row.page_id).is_none() {
                    missing.push(("block", row.page_id, -1));
                }
            }
        }
        let requests: Vec<_> = missing
            .into_iter()
            .filter_map(|(table, id, version)| {
                if !self
                    .sidebar_requested
                    .insert(format!("{space_id}:{table}:{id}"))
                {
                    return None;
                }
                Some(SyncRecordRequest::new(
                    table,
                    id,
                    Some(space_id.clone()),
                    version,
                ))
            })
            .collect();
        if !requests.is_empty() {
            self.sync.submit_sidebar_records(space_id, requests);
        }
    }

    /// Opens a location: in the active tab, or a new one. Loads what the
    /// location needs (page chunks or the db query) and persists tabs.
    pub fn open_location(&mut self, location: Location, new_tab: bool, tx: &mut Tx) {
        let location = self.resolved_location(location);
        let database_origin = self.database_origin_for(&location);
        crate::activity::log(format!("Opened {}{}", describe(&location), if new_tab { " in a new tab" } else { "" }));
        if new_tab {
            self.tabs.open_new(location);
        } else {
            self.tabs.open(location);
        }
        if let Some(tab) = self.tabs.active_tab_mut()
            && let Some(entry) = tab.entries.get_mut(tab.cursor)
        {
            entry.database_origin = database_origin;
        }
        self.workspace_menu = false;
        self.row_menu = None;
        self.open_current_page(tx);
        self.persist_tabs();
        tx.instant();
    }

    /// Middle click: opens a location in a new tab behind the current one, which stays
    /// selected. The page loads when its tab is selected.
    pub fn open_location_background(&mut self, location: Location, tx: &mut Tx) {
        let location = self.resolved_location(location);
        let database_origin = self.database_origin_for(&location);
        crate::activity::log(format!("Opened {} in a background tab", describe(&location)));
        let was_empty = self.tabs.active_tab().is_none_or(|tab| tab.current().is_none());
        self.tabs.open_background(location);
        if let Some(tab) = self.tabs.tabs.last_mut()
            && let Some(entry) = tab.entries.get_mut(tab.cursor)
        {
            entry.database_origin = database_origin;
        }
        self.workspace_menu = false;
        self.row_menu = None;
        if was_empty {
            self.open_current_page(tx);
        }
        self.persist_tabs();
        tx.instant();
    }

    /// Preserve the embedding context when navigating into a row's child pages.
    fn database_origin_for(&self, location: &Location) -> Option<String> {
        let current = self.tabs.active_tab()?.current()?;
        if current.location == *location { return current.database_origin.clone(); }
        let source = current.location.page_id();
        let mut ancestor = location.page_id().to_owned();
        let mut visited = std::collections::HashSet::new();
        while visited.insert(ancestor.clone()) && visited.len() <= 20 {
            if ancestor == source { return current.database_origin.clone(); }
            let Some(record) = self.records.get("block", &ancestor) else { break };
            if record.value["parent_table"].as_str().is_some_and(|t| t != "block") { break; }
            let Some(parent) = record.value["parent_id"].as_str() else { break };
            ancestor = parent.to_owned();
        }
        let row = self.records.get("block", location.page_id())?;
        if row.value["parent_table"] != "collection" { return None; }
        let collection = row.value["parent_id"].as_str()?;
        let page = if current.location.is_db() {
            crate::shell::containing_page(self, source)?
        } else { source.to_owned() };
        crate::shell::page_embeds_collection(self, &page, collection).then_some(page)
    }

    /// A page that is actually a database opens the database view.
    fn resolved_location(&self, location: Location) -> Location {
        match &location {
            Location::Page(id) if is_database_block(&self.records, id) => {
                Location::Db(id.clone())
            }
            _ => location,
        }
    }

    /// Correct the active tab's location once its page record has loaded: a tab that
    /// was opened as a Page (record not cached yet) must become the database view when
    /// the record turns out to be a collection_view_page / collection_view.
    /// Returns whether the active tab's location changed.
    pub(crate) fn resolve_active_location(&mut self) -> bool {
        let records = &self.records;
        let Some(tab) = self.tabs.active_tab_mut() else {
            return false;
        };
        let Some(entry) = tab.entries.get_mut(tab.cursor) else {
            return false;
        };
        let Location::Page(id) = &entry.location else {
            return false;
        };
        if !is_database_block(records, id) {
            return false;
        }
        let id = id.clone();
        entry.location = Location::Db(id);
        true
    }

    /// Rebuild the cache of the open page and all its subpages: reload each from Notion
    /// and replace the local records (memory and store), whatever their versions.
    pub fn start_rebuild(&mut self, tx: &mut Tx) {
        crate::activity::log("Rebuild cache");
        if self.rebuild.is_some() {
            return;
        }
        let Some(root) = self.active_location().map(|l| l.page_id().to_owned()) else { return };
        let mut rebuild = crate::state::Rebuild { root: root.clone(), ..Default::default() };
        rebuild.seen.insert(root.clone());
        if self.sync.submit_rebuild_page(&root).is_none() {
            self.toasts.show("Cannot rebuild the cache while offline", None, tx.clock(), TOAST_SECS);
            return;
        }
        rebuild.pending = 1;
        self.rebuild = Some(rebuild);
        tx.instant();
    }

    /// One page of a rebuild landed (`response`) or failed (None).
    pub(crate) fn rebuild_page_done(&mut self, page_id: &str, response: Option<&Value>, tx: &mut Tx) {
        /// Upper bound on pages per rebuild.
        const MAX_PAGES: usize = 2000;
        if let Some(response) = response {
            let blocks = self.replace_records(response);
            // Databases in the reloaded pages query their rows again when shown.
            for id in &blocks {
                if self.records.get("block", id).is_some_and(|r| matches!(r.value["type"].as_str(), Some("collection_view" | "collection_view_page"))) {
                    self.db.remove(id);
                }
            }
            for tab in &mut self.tabs.tabs {
                tab.editor.records_changed(&blocks);
            }
            let children = crate::sidebar_tree::subpages(&self.records, page_id);
            if let Some(rebuild) = self.rebuild.as_mut() {
                for child in children {
                    if rebuild.seen.len() >= MAX_PAGES || !rebuild.seen.insert(child.clone()) {
                        continue;
                    }
                    if self.sync.submit_rebuild_page(&child).is_some() {
                        rebuild.pending += 1;
                    }
                }
            }
        }
        let Some(rebuild) = self.rebuild.as_mut() else { return };
        rebuild.pending = rebuild.pending.saturating_sub(1);
        if response.is_some() { rebuild.done += 1 } else { rebuild.failed += 1 }
        if rebuild.pending == 0 {
            let message = match rebuild.failed {
                0 => format!("Cache rebuilt: {} page{}", rebuild.done, if rebuild.done == 1 { "" } else { "s" }),
                failed => format!("Cache rebuilt: {} page{}, {failed} failed", rebuild.done, if rebuild.done == 1 { "" } else { "s" }),
            };
            self.rebuild = None;
            self.toasts.show(message, None, tx.clock(), TOAST_SECS);
            self.open_current_page(tx);
        }
    }

    /// Scroll the active tab's page to its remembered height in this transaction, so the
    /// first frame after a tab switch or back/forward is not drawn at the top.
    pub fn restore_active_scroll(&self, tx: &mut Tx) {
        if let Some(tab) = self.tabs.active_tab() {
            tab.editor.restore_scroll_now(tx);
        }
    }

    /// Cmd-[ / Cmd-].
    pub fn go_history(&mut self, forward: bool, tx: &mut Tx) -> bool {
        let moved = match self.tabs.active_tab_mut() {
            Some(tab) => tab.go(forward).is_some(),
            None => false,
        };
        if moved {
            self.restore_active_scroll(tx);
            self.open_current_page(tx);
            self.persist_tabs();
            tx.instant();
        }
        moved
    }

    /// Queries every inline database on the page that has no state yet.
    /// The remembered view of a database block when it still exists, else its first view:
    /// (view index, view id).
    pub fn preferred_db_view(&self, block_id: &str) -> Option<(usize, String)> {
        let views = crate::db::view_ids(&self.records, block_id);
        if views.is_empty() {
            return None;
        }
        let index = self
            .db_views
            .get(block_id)
            .and_then(|remembered| views.iter().position(|view| view == remembered))
            .unwrap_or(0);
        Some((index, views[index].clone()))
    }

    /// Persist the view selected for a database block locally (per block, not synced).
    pub fn remember_db_view(&mut self, block_id: &str, view_id: &str) {
        if self.db_views.get(block_id).is_some_and(|current| current == view_id) {
            return;
        }
        self.db_views.insert(block_id.to_owned(), view_id.to_owned());
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.kv_set("db_views", &serde_json::to_string(&self.db_views).unwrap_or_default());
        }
    }

    /// Create the block's database state (if needed) on its remembered view and query it.
    fn begin_db_block(&mut self, block_id: &str) -> bool {
        let Some((index, view_id)) = self.preferred_db_view(block_id) else { return false };
        if !self.db.contains_key(block_id) {
            self.db.entry(block_id.to_owned()).or_default().view_index = index;
        }
        self.start_db_query(block_id, &view_id);
        true
    }

    /// Query a database view; its last known rows show at once (stale-while-revalidate).
    pub fn start_db_query(&mut self, block_id: &str, view_id: &str) {
        let cached = self.db_rows_cache.get(&format!("{block_id}:{view_id}")).cloned();
        let state = self.db.entry(block_id.to_owned()).or_default();
        if state.rows.is_empty() {
            if let Some(rows) = cached {
                state.rows = rows;
            }
        }
        state.loading = true;
        self.db_queried_at.insert(block_id.to_owned(), std::time::Instant::now());
        // After "Load more" a refresh keeps the larger limit, or the list would shrink; a
        // query the client adjusted (another calendar month) is re-sent as it is.
        let more = (state.limit > 0 || state.custom_query)
            .then(|| state.compiled.clone().map(|c| (c, state.limit)))
            .flatten();
        self.sync.submit_query_db(block_id, view_id, more);
    }

    /// Query the shown view with an adjusted compiled request (e.g. a calendar's filter for
    /// another month). Its current rows stay on screen until the answer lands; refreshes keep
    /// using this request.
    pub fn requery_db(&mut self, block_id: &str, compiled: serde_json::Value) {
        let Some(view_id) = self
            .db
            .get(block_id)
            .and_then(|state| crate::db::view_ids(&self.records, block_id).get(state.view_index).cloned())
        else {
            return;
        };
        let state = self.db.entry(block_id.to_owned()).or_default();
        state.compiled = Some(compiled);
        state.custom_query = true;
        state.limit = 0;
        self.start_db_query(block_id, &view_id);
    }

    /// "Load more": query the view again with one more page of rows.
    pub fn load_more_db_rows(&mut self, block_id: &str) {
        let Some(state) = self.db.get_mut(block_id) else { return };
        if state.loading_more || !state.has_more { return; }
        let Some(compiled) = state.compiled.clone() else { return };
        let Some(view_id) = crate::db::view_ids(&self.records, block_id).get(state.view_index).cloned() else { return };
        state.limit = state.next_limit();
        state.loading_more = true;
        self.sync.submit_query_db(block_id, &view_id, Some((compiled, state.limit)));
    }

    /// Persist a view's rows (bounded: 400 views, 5000 rows each).
    fn remember_db_rows(&mut self, block_id: &str, view_id: &str, mut rows: Vec<String>) {
        rows.truncate(5000);
        if self.db_rows_cache.len() >= 400 {
            if let Some(key) = self.db_rows_cache.keys().next().cloned() {
                self.db_rows_cache.remove(&key);
            }
        }
        self.db_rows_cache.insert(format!("{block_id}:{view_id}"), rows);
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.kv_set("db_rows", &serde_json::to_string(&self.db_rows_cache).unwrap_or_default());
        }
    }

    pub fn ensure_inline_dbs(&mut self, page_id: &str) {
        // Records a database view needs (its views and the collection with name + schema).
        let mut missing: Vec<(String, Vec<SyncRecordRequest>)> = Vec::new();
        for block_id in crate::sidebar_tree::inline_dbs(&self.records, page_id) {
            let Some(space_id) = self.records.get("block", &block_id).and_then(|r| r.space_id()).map(str::to_owned) else { continue };
            let mut wanted: Vec<(&str, String)> = crate::db::view_ids(&self.records, &block_id)
                .into_iter()
                .filter(|v| self.records.get("collection_view", v).is_none())
                .map(|v| ("collection_view", v))
                .collect();
            if let Some(collection) = crate::db::collection_id(&self.records, &block_id) {
                if self.records.get("collection", &collection).is_none() {
                    wanted.push(("collection", collection));
                }
            }
            let requests: Vec<_> = wanted
                .into_iter()
                .filter(|(table, id)| self.sidebar_requested.insert(format!("{space_id}:{table}:{id}")))
                .map(|(table, id)| SyncRecordRequest::new(table, id, Some(space_id.clone()), -1))
                .collect();
            if !requests.is_empty() {
                missing.push((space_id, requests));
            }
        }
        // Blocks the page chunk left out (synced originals, collapsed toggle content):
        // fetch them record by record. Plain gaps wait until the page load is done.
        let include_plain = !self.sync.loading_page(page_id);
        for (id, space) in crate::sidebar_tree::missing_tree_records(&self.records, page_id, include_plain).into_iter().take(400) {
            let Some(space_id) = space.or_else(|| self.active_space.clone()) else { continue };
            if !self.sidebar_requested.insert(format!("{space_id}:block:{id}")) {
                continue;
            }
            let request = SyncRecordRequest::new("block", id, Some(space_id.clone()), -1);
            match missing.iter_mut().find(|(space, _)| space == &space_id) {
                Some((_, requests)) => requests.push(request),
                None => missing.push((space_id, vec![request])),
            }
        }
        for (space_id, requests) in missing {
            self.sync.submit_sidebar_records(space_id, requests);
        }
        for block_id in crate::sidebar_tree::inline_dbs(&self.records, page_id) {
            if !self.db.contains_key(&block_id) {
                self.begin_db_block(&block_id);
            }
        }
    }

    /// A block with a change still waiting for Notion's acknowledgement (a fresh page is not
    /// known there yet, so loading it would fail).
    pub(crate) fn creation_unsent(&self, page_id: &str) -> bool {
        let pointer = ("block".to_owned(), page_id.to_owned());
        self.pending_writes.values().any(|touched| touched.contains(&pointer))
    }

    /// Whether opening `page_id` must load it from Notion. A page created here whose
    /// creation is still unsent has no `content` yet, but Notion does not know it either:
    /// loading it then fails with a 400 ("Could not load page") right after Cmd-N / "+".
    pub(crate) fn page_needs_load(&self, page_id: &str) -> bool {
        if self.creation_unsent(page_id) {
            return false;
        }
        crate::sidebar_tree::needs_fetch(&self.records, page_id)
            || crate::sidebar_tree::page_tree_incomplete(&self.records, page_id)
    }

    /// Loads the page when it is missing, and reloads a cached page in full when its last
    /// load is older than `crate::sync::PAGE_REVALIDATE_SECS` (stale-while-revalidate): the
    /// open-page poll only sees what is already cached, a full load also brings new blocks
    /// and everything Notion changed while the page was closed.
    pub(crate) fn revalidate_page(&mut self, page_id: &str, now: f64) {
        if self.creation_unsent(page_id) {
            return;
        }
        let due = self.page_loaded_at.get(page_id).is_none_or(|at| now - at >= crate::sync::PAGE_REVALIDATE_SECS);
        if (self.page_needs_load(page_id) || due) && self.sync.submit_load_page(page_id).is_some() {
            self.page_loaded_at.insert(page_id.to_owned(), now);
        }
    }

    /// Makes sure the active tab's location is loaded (stale-while-
    /// revalidate) and the db state exists.
    pub fn open_current_page(&mut self, tx: &mut Tx) {
        self.resolve_active_location();
        let Some(tab) = self.tabs.active_tab() else {
            return;
        };
        let Some(entry) = tab.current().cloned() else {
            return;
        };
        match &entry.location {
            Location::Page(page_id) => {
                let page_id = page_id.clone();
                self.revalidate_page(&page_id, tx.clock());
                self.ensure_page_property_records(&page_id);
                self.ensure_inline_dbs(&page_id);
            }
            Location::Db(block_id) => {
                if self.preferred_db_view(block_id).is_none() {
                    // The block's records are not loaded yet; the page load
                    // below brings them, and apply_job re-runs this.
                    self.sync.submit_load_page(block_id);
                } else if !self.db.contains_key(block_id) {
                    self.begin_db_block(block_id);
                }
            }
        }
        self.revalidate_dbs();
        // Poll the fresh state right away.
        if let Some(requests) = self.open_page_requests() {
            self.sync.submit_sync_records(requests);
        }
        self.sync.page_poll_due = tx.clock() + crate::sync::PAGE_POLL_INTERVAL;
        tx.wake_at(self.sync.page_poll_due);
    }

    /// The shown databases (the database tab, or the open page's inline ones) query their
    /// view again when the last query is older than `crate::sync::PAGE_REVALIDATE_SECS`, and
    /// refresh their schema and view records (name, properties, sort, filter) by version.
    /// The current rows stay on screen until the answer lands.
    pub(crate) fn revalidate_dbs(&mut self) {
        let blocks = match self.active_location() {
            Some(Location::Page(id)) => crate::sidebar_tree::inline_dbs(&self.records, &id),
            Some(Location::Db(id)) => vec![id],
            None => return,
        };
        let max_age = std::time::Duration::from_secs_f64(crate::sync::PAGE_REVALIDATE_SECS);
        let mut refresh: Vec<(String, Vec<SyncRecordRequest>)> = Vec::new();
        for block_id in &blocks {
            self.ensure_feed_content(block_id);
        }
        for block_id in blocks {
            // Not queried yet: opening the page starts that query.
            let Some(state) = self.db.get(&block_id) else { continue };
            if state.loading || state.loading_more
                || self.db_queried_at.get(&block_id).is_some_and(|at| at.elapsed() < max_age)
            {
                continue;
            }
            let views = crate::db::view_ids(&self.records, &block_id);
            let Some(view_id) = views.get(state.view_index).cloned() else { continue };
            self.start_db_query(&block_id, &view_id);
            let Some(space_id) = self.records.get("block", &block_id).and_then(|r| r.space_id()).map(str::to_owned) else { continue };
            let mut pointers: Vec<(&str, String)> = views.into_iter().map(|v| ("collection_view", v)).collect();
            pointers.extend(crate::db::collection_id(&self.records, &block_id).map(|c| ("collection", c)));
            let requests = pointers.into_iter().filter_map(|(table, id)| {
                let version = self.records.get(table, &id)?.version as i64;
                Some(SyncRecordRequest::new(table, id, Some(space_id.clone()), version))
            });
            match refresh.iter_mut().find(|(space, _)| space == &space_id) {
                Some((_, list)) => list.extend(requests),
                None => refresh.push((space_id.clone(), requests.collect())),
            }
        }
        for (space_id, requests) in refresh {
            if !requests.is_empty() {
                self.sync.submit_sidebar_records(space_id, requests);
            }
        }
    }

    /// Notion's feed view renders each row's page content. Load the content blocks of the
    /// visible feed rows (bounded) once the row pages are known to be incomplete or missing.
    pub(crate) fn ensure_feed_content(&mut self, block_id: &str) {
        let Some(state) = self.db.get(block_id) else { return };
        let view_id = crate::db::view_ids(&self.records, block_id)
            .get(state.view_index)
            .cloned()
            .unwrap_or_default();
        if crate::db::view_kind(&self.records, &view_id) != crate::db::ViewKind::Feed {
            return;
        }
        let rows: Vec<String> = if state.grouped {
            state.groups.iter().flat_map(|group| group.rows.iter().cloned()).collect()
        } else {
            state.rows.clone()
        };
        let mut started = 0;
        for row_id in rows.into_iter().take(30) {
            if started >= 8 {
                break;
            }
            if self.page_errors.contains_key(&row_id)
                || self.sync.loading_page(&row_id)
                || self.page_loaded_at.contains_key(&row_id)
            {
                continue;
            }
            let needs = crate::sidebar_tree::needs_fetch(&self.records, &row_id)
                || crate::sidebar_tree::page_tree_incomplete(&self.records, &row_id);
            if !needs {
                continue;
            }
            if self.sync.submit_load_page(&row_id).is_some() {
                self.page_loaded_at.insert(row_id, 0.0);
                started += 1;
            }
        }
    }

    /// After login/launch: put something on screen when the tab is empty.
    fn ensure_first_page(&mut self, tx: &mut Tx) {
        // Older versions opened the sole private id even when Notion returned
        // only a role. Recover that single placeholder, preserving real tabs.
        if let Some(tab) = self.tabs.active_tab().filter(|tab| tab.current().is_some()) {
            let stale = self.current_page().is_some_and(|id| {
                self.records.block(id).is_some_and(|block| block.block_type().is_empty())
                    && self.active_space_view_id().and_then(|v| self.records.space_view(v))
                        .is_some_and(|view| view.private_pages().any(|page| page == id))
            });
            if !stale || tab.pinned || tab.entries.len() != 1 || self.tabs.tabs.len() != 1 {
                return;
            }
        }
        let first = self
            .space_view_pages()
            .into_iter()
            .next()
            .map(|id| self.resolved_location(Location::Page(id)));
        if let Some(location) = first {
            set_tab_location(self, location);
            self.open_current_page(tx);
            self.persist_tabs();
        }
    }

    /// Top-level pages of the active space view: favorites first, then
    /// teamspaces, then private.
    pub fn space_view_pages(&self) -> Vec<String> {
        let Some(view_id) = self.active_space_view_id() else {
            return Vec::new();
        };
        let Some(view) = self.records.space_view(view_id) else {
            return Vec::new();
        };
        let mut pages: Vec<String> = Vec::new();
        let mut push = |ids: Vec<&str>| {
            for id in ids {
                if !pages.iter().any(|seen| seen == id) {
                    pages.push(id.to_owned());
                }
            }
        };
        use crate::sidebar_tree::{SectionKind, shown_at_top};
        push(view.bookmarked_pages().filter(|id| shown_at_top(&self.records, SectionKind::Favorites, id)).collect());
        for team_id in self.sidebar.teams(view) {
            if let Some(team) = self.records.team(team_id) {
                push(team.pages().filter(|id| shown_at_top(&self.records, SectionKind::Teamspaces, id)).collect());
            }
        }
        push(view.private_pages().filter(|id| shown_at_top(&self.records, SectionKind::Private, id)).collect());
        pages
    }

    /// The active tab's current location.
    pub fn active_location(&self) -> Option<Location> {
        self.tabs
            .active_tab()
            .and_then(|tab| tab.current().map(|entry| entry.location.clone()))
    }

    /// The active tab's page id (databases excluded).
    pub fn current_page(&self) -> Option<&str> {
        match &self.tabs.active_tab()?.current()?.location {
            Location::Page(id) => Some(id.as_str()),
            Location::Db(_) => None,
        }
    }

    /// The syncRecordValues request set for polling the open page: the page
    /// block plus its cached content tree, each with its version.
    fn open_page_requests(&self) -> Option<Vec<SyncRecordRequest>> {
        let space_id = self.active_space.clone()?;
        let mut pages: Vec<String> = self.current_page().map(str::to_owned).into_iter().collect();
        // The second windows' pages are polled with the main window's.
        if self.role == crate::windows::Role::Main {
            for page in crate::windows::second_pages() {
                if !pages.contains(&page)
                    && self.records.block(&page).is_some_and(|b| !matches!(b.block_type(), "collection_view_page" | "collection_view"))
                {
                    pages.push(page);
                }
            }
        }
        if pages.is_empty() {
            return None;
        }
        let mut requests = Vec::new();
        for page_id in pages {
            requests.extend(self.page_requests(&page_id, &space_id));
        }
        Some(requests)
    }

    /// One page's poll requests: the page block plus its cached content tree, with versions.
    fn page_requests(&self, page_id: &str, space_id: &str) -> Vec<SyncRecordRequest> {
        let page_id = page_id.to_owned();
        let space_id = space_id.to_owned();
        let page_version = self
            .records
            .get("block", &page_id)
            .map(|record| record.version as i64)
            .unwrap_or(-1);
        let mut requests = vec![SyncRecordRequest::new(
            "block",
            &page_id,
            Some(space_id.clone()),
            page_version,
        )];
        // The whole cached tree (toggles, callouts, columns, tables…), not only the page's
        // direct children; subpages and databases are polled as blocks but not descended.
        let mut stack: Vec<String> = self.records.get("block", &page_id)
            .map(|block| block.value["content"].as_array().into_iter().flatten().rev().filter_map(|c| c.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let mut seen: FxHashSet<String> = FxHashSet::default();
        let mut tree: Vec<SyncRecordRequest> = Vec::new();
        while let Some(id) = stack.pop() {
            if tree.len() >= crate::sync::PAGE_POLL_MAX_TREE {
                break;
            }
            if id == page_id || !seen.insert(id.clone()) {
                continue;
            }
            let record = self.records.get("block", &id);
            let version = record.map(|record| record.version as i64).unwrap_or(-1);
            tree.push(SyncRecordRequest::new("block", &id, Some(space_id.clone()), version));
            let Some(record) = record else { continue };
            if matches!(record.value["type"].as_str(), Some("page" | "collection_view_page" | "collection_view")) {
                continue;
            }
            stack.extend(record.value["content"].as_array().into_iter().flatten().rev().filter_map(|c| c.as_str().map(str::to_owned)));
        }
        // A long page does not fit in one poll: each poll checks the next window of its tree
        // (wrapping), so its end is checked too and not only by the next full reload.
        let window = crate::sync::PAGE_POLL_MAX_RECORDS - 1;
        if tree.len() <= window {
            requests.extend(tree);
        } else {
            let start = (self.sync.page_poll_round * window) % tree.len();
            requests.extend(tree.iter().cycle().skip(start).take(window).cloned());
        }
        requests
    }

    /// App focus (or a manual refresh): poll the open page now.
    pub fn focus_refresh(&mut self, tx: &mut Tx) {
        if self.phase != crate::state::Phase::Ready || !self.sync.is_ready() {
            return;
        }
        // Back from another app (often Notion itself): reload the page in full when due.
        if let Some(page_id) = self.current_page().map(str::to_owned) {
            self.revalidate_page(&page_id, tx.clock());
        }
        self.revalidate_dbs();
        if let Some(requests) = self.open_page_requests() {
            self.sync.submit_sync_records(requests);
        }
        self.sync.page_poll_due = tx.clock() + crate::sync::PAGE_POLL_INTERVAL;
        tx.wake_at(self.sync.page_poll_due);
    }

    /// Resyncs records after a failed batch (rollback).
    pub fn resync_records(&mut self, ids: &[(String, String)], _tx: &mut Tx) {
        let Some(space_id) = self.active_space.clone() else {
            return;
        };
        let requests: Vec<SyncRecordRequest> = ids
            .iter()
            .map(|(table, id)| {
                let space = if table == "block" {
                    Some(space_id.clone())
                } else {
                    None
                };
                SyncRecordRequest::new(table.clone(), id.clone(), space, -1)
            })
            .collect();
        if !requests.is_empty() {
            self.sync.submit_sync_records(requests);
        }
    }

    /// Blocks changed remotely: every tab's editor drops their layouts, so a tab coming
    /// back to a page (or a nested block, e.g. inside a toggle or callout) shows the new state.
    /// Blocks whose next server copy is the echo of a local write (unsent or awaiting its
    /// refresh): merging those is no news from Notion.
    fn own_echoes(&self) -> FxHashSet<String> {
        self.pending_writes.values().flatten().chain(self.awaiting_refresh.keys())
            .filter(|(table, _)| table == "block")
            .map(|(_, id)| id.clone())
            .collect()
    }

    /// Counts a merge as an update from Notion (the sync icon's pulse) when it changed a
    /// block of the open page that was not our own write.
    pub(crate) fn note_remote_update(&mut self, blocks: &[String], own: &FxHashSet<String>) {
        let Some(page_id) = self.current_page() else { return };
        let on_page = |id: &str| {
            let mut current = id;
            for _ in 0..64 {
                if current == page_id {
                    return true;
                }
                let Some(parent) = self.records.block(current).and_then(|b| b.parent_id()) else { return false };
                current = parent;
            }
            false
        };
        if blocks.iter().any(|id| !own.contains(id) && on_page(id)) {
            self.remote_updates = self.remote_updates.wrapping_add(1);
        }
    }

    pub fn blocks_changed(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        for tab in &mut self.tabs.tabs {
            tab.editor.records_changed(ids);
        }
    }

    /// Tells the active editor which blocks changed remotely.
    pub fn notify_editor_records_changed(&mut self) {
        let page_id = match self.current_page() {
            Some(id) => id.to_owned(),
            None => return,
        };
        let changed: Vec<String> = self
            .records
            .get("block", &page_id)
            .map(|record| {
                record.value["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|child| child.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(tab) = self.tabs.active_tab_mut() {
            let mut ids = changed;
            ids.push(page_id);
            tab.editor.records_changed(&ids);
        }
    }

    /// The other window changed records or toggles: the active editor drops the layouts of
    /// every block it shows (any of them may have changed) and rebuilds its structure.
    pub fn notify_editor_page_changed(&mut self) {
        let Some(page_id) = self.active_location().map(|l| l.page_id().to_owned()) else { return };
        let mut ids: Vec<String> = self.flattened.iter().map(|block| block.id.clone()).collect();
        ids.push(page_id);
        if let Some(tab) = self.tabs.active_tab_mut() {
            tab.editor.records_changed(&ids);
        }
    }

    /// A sidebar row was expanded/collapsed.
    pub fn toggle_sidebar_row(&mut self, id: &str, tx: &mut Tx) {
        crate::activity::log(format!("Expanded/collapsed sidebar row {}", crate::activity::short(id)));
        if self.sidebar.toggle(id) {
            if self.records.team(id).is_none()
                && crate::sidebar_tree::needs_fetch(&self.records, id)
                && !self.creation_unsent(id)
            {
                self.sync.submit_load_page(id);
            }
            self.fetch_missing_sidebar_records();
        }
        tx.instant();
    }

    /// Hover prefetch for sidebar rows (spec 5.1: prefetch + cache).
    pub fn prefetch_page(&mut self, id: &str) {
        if self.prefetched.contains(id) || !crate::sidebar_tree::needs_fetch(&self.records, id) || self.creation_unsent(id) {
            return;
        }
        self.prefetched.insert(id.to_owned());
        self.sync.submit_load_page(id);
    }

    /// Editor toggle state (SetToggle effect): local + persisted.
    pub fn set_toggle(&mut self, block_id: &str, open: bool) {
        if open {
            self.toggles_open.insert(block_id.to_owned());
        } else {
            self.toggles_open.remove(block_id);
        }
        self.toggles_version += 1;
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.toggle_set(block_id, open);
        }
    }

    /// Quick find input changed: local hits now, remote search debounced.
    pub fn quick_find_changed(&mut self) {
        let query = self.quick_find.query.text.trim().to_owned();
        self.quick_find.hits = crate::quick_find::local_hits(self, &query);
        self.quick_find.selected = 0;
        let Some(client) = self.sync.client.clone() else {
            self.quick_find.remote.cancel();
            return;
        };
        if query.is_empty() {
            self.quick_find.remote.cancel();
            return;
        }
        let space_id = self.active_space.clone().unwrap_or_default();
        self.quick_find
            .remote
            .request((client, space_id, query), |(client, space_id, query)| {
                let response = client
                    .search_quick_find(&query, &space_id, &[], &[])
                    .unwrap_or(serde_json::Value::Null);
                (query, response)
            });
    }

    // The write path lives in writes.rs.
}

fn is_database_block(records: &notion_model::RecordMap, id: &str) -> bool {
    records.get("block", id).is_some_and(|record| {
        matches!(
            record.value["type"].as_str(),
            Some("collection_view_page" | "collection_view")
        )
    })
}

/// Version of a cached team record, or -1 when it is not loaded yet.
fn team_record_version(records: &notion_model::RecordMap, id: &str) -> i64 {
    records.team(id).map_or(-1, |team| team.0.version as i64)
}

/// A location for the activity log: its kind and the end of its id, never its title.
fn describe(location: &Location) -> String {
    match location {
        Location::Page(id) => format!("page {}", crate::activity::short(id)),
        Location::Db(id) => format!("database {}", crate::activity::short(id)),
    }
}

/// Applies the write machine's effects (toasts, kill switch, resends).
fn apply_wq_effects(
    s: &mut AppState,
    effects: rune::machine::Effects<crate::sync::WqEffect>,
    now: f64,
) -> bool {
    let mut changed = false;
    for effect in effects {
        changed = true;
        match effect {
            crate::sync::WqEffect::WakeAt(_) => {
                // advance_timers polls wq.scheduled() and wakes on its own.
            }
            crate::sync::WqEffect::ResendQueue => {
                if let Some(pump) = s.sync.pump() {
                    pump.resend_pending();
                }
            }
            crate::sync::WqEffect::KillSwitch => {
                if let Some(client) = s.sync.client.clone() {
                    client.set_read_only(true);
                }
            }
            // The kill switch is an error worth a report; "Back online" and the like are notes.
            crate::sync::WqEffect::ShowToast(message) if s.wq.is_read_only() => {
                s.error_at("Sync", message, now);
            }
            crate::sync::WqEffect::ShowToast(message) => {
                s.toasts.show(message, None, now, TOAST_SECS);
            }
        }
    }
    changed
}

/// Parses a mention-menu search response into editor results.
fn parse_mention_results(value: &Value) -> Vec<notion_editor::MentionResult> {
    use notion_editor::{MentionKind, MentionResult};
    value["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|result| {
            let id = result["id"].as_str()?.to_owned();
            let title = value["recordMap"]["block"][&id]["value"]["value"]["properties"]["title"]
                .as_array()
                .map(|segments| {
                    segments
                        .iter()
                        .filter_map(|segment| segment[0].as_str())
                        .collect::<String>()
                })
                .unwrap_or_else(|| "New page".to_owned());
            Some(MentionResult {
                kind: MentionKind::Page,
                id,
                title,
                icon: None,
            })
        })
        .collect()
}

/// The workspace menu: switch the active workspace. Its tabs replace the current ones,
/// which stay stored with their workspace for when you come back.
pub fn switch_space(s: &mut AppState, space_id: &str, tx: &mut Tx) {
    crate::activity::log(format!("Switched workspace {}", crate::activity::short(space_id)));
    if s.active_space.as_deref() == Some(space_id) {
        s.workspace_menu = false;
        tx.instant();
        return;
    }
    s.active_space = Some(space_id.to_owned());
    s.adopt_space_tabs();
    if let Some(client) = s.sync.client.clone() {
        client.set_space_id(Some(space_id.to_owned()));
    }
    if let Some(store) = s.store.as_ref().map(|store| store.handle().clone()) {
        store.kv_set(
            "active_space",
            &serde_json::to_string(space_id).unwrap_or_default(),
        );
    }
    s.workspace_menu = false;
    s.sidebar.expanded.clear();
    s.sync.submit_sidebar_sections(space_id);
    s.fetch_missing_sidebar_records();
    s.restore_active_scroll(tx);
    s.open_current_page(tx);
    s.ensure_first_page(tx);
    tx.instant();
}

/// Install a location without keeping the previous entry in history.
pub fn set_tab_location(s: &mut AppState, location: Location) {
    let location = s.resolved_location(location);
    s.tabs.open(location.clone());
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.entries = vec![Entry {
            database_origin: None,
            location,
            scroll_y: 0.0,
        }];
        tab.cursor = 0;
    }
}

#[cfg(test)]
mod poll_tests {
    use crate::state::AppState;
    use serde_json::json;

    /// Remote edits inside toggles, callouts or tables must be polled too, not only the
    /// page's direct children; subpages are polled but not descended.
    #[test]
    fn page_requests_cover_the_nested_tree() {
        let mut state = AppState::default();
        let block = |id: &str, kind: &str, content: &[&str]| json!({"value": {"value": {"id": id, "type": kind, "version": 1, "content": content}}});
        state.merge_records(&json!({"recordMap": {"block": {
            "page": block("page", "page", &["toggle", "sub"]),
            "toggle": block("toggle", "toggle", &["inner"]),
            "inner": block("inner", "callout", &["deep"]),
            "deep": block("deep", "text", &[]),
            "sub": block("sub", "page", &["sub-child"]),
            "sub-child": block("sub-child", "text", &[]),
        }}}));
        let ids: Vec<String> = state.page_requests("page", "space").into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["page", "toggle", "inner", "deep", "sub"]);
    }

    /// Changes from Notion on the open page count as an update (the sync icon pulses);
    /// echoes of our own writes and blocks of other pages do not.
    #[test]
    fn remote_changes_on_the_open_page_count_as_updates() {
        let mut state = AppState::default();
        let block = |id: &str, parent: &str, version: u64, content: &[&str]| json!({"value": {"value": {"id": id, "type": "text", "version": version, "parent_id": parent, "content": content}}});
        state.merge_records(&json!({"recordMap": {"block": {
            "page": block("page", "space", 1, &["toggle"]),
            "toggle": block("toggle", "page", 1, &["inner"]),
            "inner": block("inner", "toggle", 1, &[]),
            "other": block("other", "space", 1, &[]),
        }}}));
        crate::flows::set_tab_location(&mut state, crate::tabs::Location::Page("page".into()));
        let own: rustc_hash::FxHashSet<String> = ["inner".to_owned()].into_iter().collect();
        state.note_remote_update(&["other".into()], &own);
        state.note_remote_update(&["inner".into()], &own);
        assert_eq!(state.remote_updates, 0);
        state.note_remote_update(&["inner".into()], &Default::default());
        assert_eq!(state.remote_updates, 1);
    }

    /// A page longer than one poll is checked window by window: its end must be polled
    /// too, not only after the next full reload (a long page looked half synced).
    #[test]
    fn long_pages_are_polled_window_by_window() {
        let mut state = AppState::default();
        let count = crate::sync::PAGE_POLL_MAX_RECORDS * 2;
        let children: Vec<String> = (0..count).map(|i| format!("b{i}")).collect();
        let mut blocks = serde_json::Map::new();
        blocks.insert("page".into(), json!({"value": {"value": {"id": "page", "type": "page", "version": 1, "content": children}}}));
        for id in &children {
            blocks.insert(id.clone(), json!({"value": {"value": {"id": id, "type": "text", "version": 1}}}));
        }
        state.merge_records(&json!({"recordMap": {"block": blocks}}));
        let mut polled = std::collections::HashSet::new();
        for round in 0..3 {
            state.sync.page_poll_round = round;
            let ids: Vec<String> = state.page_requests("page", "space").into_iter().map(|r| r.id).collect();
            assert!(ids.len() <= crate::sync::PAGE_POLL_MAX_RECORDS);
            assert_eq!(ids[0], "page");
            polled.extend(ids);
        }
        assert!(children.iter().all(|id| polled.contains(id)));
    }

    /// A shown database queries its rows again once its last query is old enough,
    /// keeping the rows it already shows.
    #[test]
    fn shown_databases_requery_when_stale() {
        let mut state = AppState::default();
        state.merge_records(&json!({"recordMap": {"block": {"db": {"value": {"value": {
            "id": "db", "type": "collection_view_page", "version": 1, "view_ids": ["v1"], "space_id": "space"
        }}}}}}));
        state.tabs.open(crate::tabs::Location::Db("db".into()));
        state.start_db_query("db", "v1");
        let db = state.db.get_mut("db").unwrap();
        db.loading = false;
        db.rows = vec!["row".into()];
        state.revalidate_dbs();
        assert!(!state.db["db"].loading, "a fresh query is not repeated");
        state.db_queried_at.insert("db".into(), std::time::Instant::now() - std::time::Duration::from_secs(60));
        state.revalidate_dbs();
        assert!(state.db["db"].loading);
        assert_eq!(state.db["db"].rows, ["row"]);
    }

    #[test]
    fn merge_reports_changed_nested_blocks() {
        let mut state = AppState::default();
        let deep = |version: u64, text: &str| json!({"recordMap": {"block": {"deep": {"value": {"value": {"id": "deep", "type": "text", "version": version, "properties": {"title": [[text]]}}}}}}});
        state.merge_records(&deep(1, "old"));
        assert_eq!(state.merge_records_changed(&deep(1, "old")).1, Vec::<String>::new());
        assert_eq!(state.merge_records_changed(&deep(2, "new")).1, ["deep"]);
    }

    /// A tab opened as a Page before its database record was cached switches to the
    /// database view as soon as the loaded record turns out to be collection_view_page.
    #[test]
    fn database_page_upgrades_to_database_view_after_load() {
        let mut state = AppState::default();
        crate::flows::set_tab_location(&mut state, crate::tabs::Location::Page("db".into()));
        assert_eq!(state.active_location(), Some(crate::tabs::Location::Page("db".into())));
        state.apply_job(
            crate::sync::JobKind::LoadPage("db".into()),
            Ok(json!({"recordMap": {"block": {"db": {"value": {"value": {
                "id": "db", "type": "collection_view_page", "version": 1,
                "space_id": "space", "view_ids": ["v1"]
            }}}}}})),
            &mut rune::Tx::default(),
        );
        assert_eq!(state.active_location(), Some(crate::tabs::Location::Db("db".into())));
        assert!(state.db.contains_key("db"));
    }

    /// Cached teamspaces are re-requested with their version once per session, so a
    /// rename or new icon in Notion replaces the stale cache (missing teams use -1).
    #[test]
    fn cached_teamspaces_are_refreshed_with_their_version() {
        let mut state = AppState::default();
        state.merge_records(&json!({"recordMap": {
            "space": {"space-1": {"value": {"value": {"id": "space-1", "version": 1, "name": [["Lab"]]}}}},
            "user_root": {"u": {"value": {"value": {"id": "u", "version": 1, "space_view_pointers": [{"id": "sv", "spaceId": "space-1"}]}}}},
            "space_view": {"sv": {"value": {"value": {
                "id": "sv", "version": 1, "space_id": "space-1", "joined": true,
                "joined_teams": ["team-old", "team-new"], "private_pages": [], "bookmarked_pages": []
            }}}},
            "team": {"team-old": {"value": {"value": {
                "id": "team-old", "version": 7, "space_id": "space-1",
                "name": [["Website"]], "team_pages": []
            }}}}
        }}));
        state.refresh_spaces();
        assert_eq!(crate::flows::team_record_version(&state.records, "team-old"), 7);
        assert_eq!(crate::flows::team_record_version(&state.records, "team-new"), -1);
        state.fetch_missing_sidebar_records();
        assert!(state.sidebar_requested.contains("space-1:team:team-old"));
        assert!(state.sidebar_requested.contains("space-1:team:team-new"));
    }
}
