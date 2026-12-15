//! Window-local progress for fetching missing content, not background checks.
use crate::state::{AppState, Phase};
use crate::sync::JobKind;
use notion_ui::Pal;
use rune::{El, Live, Tx, row};

const DELAY: f64 = 0.45;
const FADE: f64 = 0.25;

pub struct SyncProgress {
    gaps: Option<(String, u64, Vec<String>)>,
    scope: Option<String>,
    started: Option<f64>,
    visible: bool,
    hide_at: Option<f64>,
    opacity: Live<f32>,
}

impl Default for SyncProgress {
    fn default() -> Self {
        Self { gaps: None, scope: None, started: None, visible: false, hide_at: None, opacity: Live::new(0.0) }
    }
}

impl SyncProgress {
    fn advance(&mut self, scope: Option<String>, now: f64) -> (bool, Option<f64>) {
        let before = (self.visible, self.hide_at.is_some());
        // Navigation, logout and workspace switches must not inherit another page's bar.
        if self.scope != scope {
            self.scope = scope;
            self.started = None;
            self.visible = false;
            self.hide_at = None;
        }
        if self.scope.is_some() {
            let started = *self.started.get_or_insert(now);
            if now >= started + DELAY {
                self.visible = true;
            }
        } else if before.0 {
            self.hide_at = Some(now + FADE);
        }
        if self.hide_at.is_some_and(|at| now >= at) {
            self.hide_at = None;
        }
        self.opacity.set(if self.visible { 1.0 } else { 0.0 });
        let next = if self.scope.is_some() && !self.visible {
            self.started.map(|at| at + DELAY)
        } else { self.hide_at };
        (before != (self.visible, self.hide_at.is_some()), next)
    }
}

fn fetching_changes(s: &mut AppState, page: &str, scope: &str) -> bool {
    // Polling can run every frame. Walk the page tree only once per record revision.
    let mut fetching_gap = |id: Option<&String>| {
        let revision = s.records.revision();
        if s.sync_progress.gaps.as_ref().is_none_or(|(key, rev, _)| key != scope || *rev != revision) {
            let ids = crate::sidebar_tree::missing_tree_records(&s.records, page, true)
                .into_iter().map(|(id, _)| id).collect();
            s.sync_progress.gaps = Some((scope.to_owned(), revision, ids));
        }
        let gaps = &s.sync_progress.gaps.as_ref().unwrap().2;
        id.map_or_else(|| !gaps.is_empty(), |id| gaps.contains(id))
    };
    s.sync.jobs.values().any(|job| match job {
        JobKind::RebuildPage(id) => id == page,
        JobKind::LoadPage(id) => id == page && fetching_gap(None),
        JobKind::SyncRecords(ids) => ids.iter().any(|id| s.records.get("block", id).is_none() && fetching_gap(Some(id))),
        JobKind::SidebarRecords(ids) => ids.iter().any(|(table, id)| {
            table == "block" && s.records.get("block", id).is_none() && fetching_gap(Some(id))
        }),
        JobKind::QueryDb { block_id, .. } => block_id == page && s.db.get(page).is_some_and(|db| db.loading_more),
        _ => false,
    })
}

pub fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let scope = (s.phase == Phase::Ready && !s.wq.is_offline() && !s.wq.needs_login() && !s.wq.is_read_only())
        .then(|| s.tabs.active_tab().and_then(|tab| tab.current()))
        .flatten()
        .filter(|_| !s.sync.jobs.is_empty())
        .map(|entry| entry.location.page_id().to_owned())
        .and_then(|page| {
            let scope = format!("{}:{page}", s.active_space.as_deref().unwrap_or(""));
            fetching_changes(s, &page, &scope).then_some(scope)
        });
    let (changed, next) = s.sync_progress.advance(scope, now);
    if let Some(at) = next { tx.wake_at(at); }
    changed
}

pub fn view(s: &AppState, pal: &'static Pal) -> El {
    let progress = &s.sync_progress;
    let color = pal.notion_color("blue");
    // Always keep the opacity host mounted, so even poll-driven changes fade smoothly.
    let mut bar = row().key("sync-progress")
        .pin(Some(0.0), Some(48.0), Some(0.0), None).h(2.0)
        .clip_soft(0.0).inert().a11y_hidden()
        .live_opacity(progress.opacity.smooth_with(rune::Curve::tween(FADE as f32, rune::Easing::EASE_IN_OUT)));
    if progress.visible || progress.hide_at.is_some() {
        bar = bar.fill(color.alpha(0.06)).child(
            row().key("sync-progress-sweep").w_full().h(2.0)
                .linear_gradient(std::f32::consts::FRAC_PI_2, [
                    (0.0, color.alpha(0.0)), (0.35, color.alpha(0.0)),
                    (0.5, color.alpha(0.65)), (0.65, color.alpha(0.0)),
                    (1.0, color.alpha(0.0)),
                ])
                .looping(rune::LoopSpec::slide(1.6, [-0.8, 0.0], [0.8, 0.0])),
        );
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_checks_stay_hidden() {
        let mut p = SyncProgress::default();
        assert_eq!(p.advance(Some("page".into()), 0.0), (false, Some(DELAY)));
        assert_eq!(p.advance(None, 0.2), (false, None));
        assert!(!p.visible);
    }

    #[test]
    fn slow_reads_show_then_fade_and_stop_animating() {
        let mut p = SyncProgress::default();
        p.advance(Some("page".into()), 0.0);
        assert_eq!(p.advance(Some("page".into()), DELAY), (true, None));
        assert!(p.visible);
        assert_eq!(p.advance(None, 1.0), (true, Some(1.0 + FADE)));
        assert!(!p.visible);
        assert_eq!(p.advance(None, 1.0 + FADE), (true, None));
        assert!(p.hide_at.is_none());
    }

    #[test]
    fn another_page_gets_its_own_delay() {
        let mut p = SyncProgress::default();
        p.advance(Some("page".into()), 0.0);
        p.advance(Some("page".into()), DELAY);
        assert_eq!(p.advance(Some("other".into()), 1.0), (true, Some(1.0 + DELAY)));
        assert!(!p.visible);
    }
}
