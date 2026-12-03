# Rotion – Spezifikation V1

Native macOS-App für Notion, gebaut mit [Rune](https://github.com/anomalyco/rune). Architektur- und Performance-Muster stammen aus [opencode-rune](https://github.com/anomalyco/opencode-rune).
**Oberstes Ziel:** Das Bearbeiten von Seiten soll sich **genau wie der Notion-Editor** anfühlen. Referenz ist das beobachtete Verhalten von Notion (Web-Client `23.13.20261130`). Bei Zweifeln gilt das Verhalten in Notion.

Grundlage dieser Spezifikation sind drei Dinge: die Grilling-Session, die Rune-Analysen und Mitschnitte auf der Testseite „Notion Rune Lab“ (siehe `fixtures/notion-capture/SUMMARY.md`).

---

## 1. Rahmen

- **Zweck:** Showcase und Eigennutzung. Gebaut wird nur lokal, als unsignierte `.app` (ad-hoc via `scripts/mac-app`).
- **Oberfläche:** UI auf Englisch. Hell- und Dunkelmodus folgen dem System.
- **Optik:**
  - **Chrome** (Sidebar, Tabs, ⌘P) im eigenen Stil von opencode-rune: dicht, auf Tastatur ausgelegt, minimal.
  - **Editorbereich** mit den Notion-Metriken: Abstände, Block-Paddings, Zeilenhöhen, blaue Blockauswahl, Position der Hover-Handles, Placeholder.
  - **Schriften:** im Editor SF Pro und SF Mono wie bei Notion, im Chrome Inter.
  - **Seitenformat** aus Notion (Font Default/Serif/Mono, Small text, Full width) wird **ignoriert**: immer Default.
  - **Farben** (Annotationen, Callouts, Select-Tags): **eigene Palette**, die Notions 10 Farbnamen auf die opencode-rune-Ästhetik abbildet, für Hell und Dunkel.
- **Ort:** Cargo-Workspace in diesem Verzeichnis, Bundle-ID `com.wanner.rotion`, Git-Repo **nur lokal**. Der Rune-Fork liegt als lokaler Checkout unter `vendor/rune`, die Patches sind Commits auf einem eigenen Branch.
- **Tests:** Headless-Snapshots mit Rune (`--snap`, `--script`, `--tree`). **Ausnahme:** Golden-Tests für die Editor-Geometrie (eigenes Layout gegen Runtime) und für das Op-Mapping gegen die Mitschnitte.
- **Performance:** keine harten Budgets. Regel: niemals Disk- oder Netz-I/O im UI-Thread.

## 2. Phasen („Breite zuerst“)

| Phase | Inhalt |
|---|---|
| **P0** | Rune-Fork mit den Patches P1 und P2 · Client für die interne API inkl. Login · Record-Store mit SQLite · Ops-Modell und Write-Queue (Mitschnitte zu Lesepfad, Sidebar, `queryCollection`, Upload und Mentions liegen vor, siehe `fixtures/notion-capture/SUMMARY2.md`) |
| **P1** | Ganze App in der Breite: Login, Workspace-Switcher, Sidebar, Tabs, ⌘P, DB-Tabelle. Seiten erscheinen über den **eigenen Layout-Renderer nur lesend** (virtualisiert). Der Renderer ist gleichzeitig die Basis des Editors. |
| **P2** | Editor-Verhalten (Abschnitt 7) vollständig |
| **P3** | Extras: Bilder-Upload, Mentions, URL-Paste-Menü, Emoji-Picker, Feinschliff |

---

## 3. Technik

### 3.1 Rune
- Eigener **Fork**, gepinnt auf einen Commit des `dev`-Branches, mit den vendored Patches wie bei opencode-rune. Rune nimmt keine PRs an; für die Patches eröffnen wir parallel Issues upstream.
- Grundsatz: zuerst Workarounds, ein Fork-Patch nur dort, wo er das Gefühl spürbar verbessert. Patches in V1:
  - **P1:** `rune_text::measure::with_text_system` wird öffentlich. Die App layoutet dann auf genau dem `TextSystem` der Runtime und teilt sich deren Cache.
  - **P2:** Ein `Tx::text_flow`-PickRead liefert das tatsächlich gemalte `TextFlow`, Origin und Scale. Dient zur Verifikation und zum Debugging.
- Nicht in V1: a11y für den Editor (P3), Look Up und Services (P4).

### 3.2 Crates

| Crate | Aufgabe |
|---|---|
| `notion-api` | Interne Notion-API (`app.notion.com/api/v3`). `ureq` in Worker-Threads, Adapter-Schicht für Endpoints und Payloads, 429/Retry-After, browserähnlicher User-Agent, Kill-Switch auf Read-only |
| `notion-model` | Record-Map (Block, Space, Collection, Collection-View, User …), CRDT-Textmodell, Operationen und Transaktionen, lokales Anwenden, Inverse für Undo |
| `notion-store` | SQLite (`rusqlite` bundled): Records, persistente Write-Queue, Tabs, UI-Zustand (z. B. Toggle-Zustand), Bild-Cache-Index. Lesen aus dem Speicher, Schreiben verzögert auf Disk |
| `notion-editor` | Eigener Dokument-Editor: Layout-Cache, Caret, Selektion, Eingabe und IME, Struktur-Aktionen, Undo, Clipboard, Drag |
| `notion-ui` | Design-System: `Pal` (Theme-JSON), `TextStyle`, Editor-Metriken wie Notion, Widgets (Popover, Toast, Menüs) |
| `app` | Shell, Views, State (`Tracked<T>`), State-Machines (`rune::machine`), Tick-Phasen Ingest → Derive → React → Persist |

Aus opencode-rune übernehmen wir `memo` pro Zeile oder Block mit Versions-Tupel, `Tracked` + `region`, Hover über `El::hover` und langsame Arbeit in `on_ready` bzw. Workern. Kernel, Slots, Feature-Crates und Luau-Plugins übernehmen wir nicht.

### 3.3 Interne Notion-API

Es wird **nur die interne API** genutzt. Die ToS-Grauzone und das Bruchrisiko sind für die Eigennutzung akzeptiert.

- **Auth:**
  - **Login-Fenster:** ein separates natives `NSWindow` mit `WKWebView` (objc2) auf `app.notion.com/login`. Nach dem Login liest die App `token_v2` und `notion_user_id` aus `WKHTTPCookieStore` und legt sie im Keychain ab.
  - **Fallback:** Token manuell einfügen, falls SSO oder Google im WebView blockiert.
- **Header:** `cookie` (`token_v2`, `notion_user_id`), `notion-client-version`, `notion-audit-log-platform`, `x-notion-active-user-header`, `x-notion-space-id`, `x-notion-cell-hint(-source)`, `origin: https://app.notion.com` und ein browserähnlicher `User-Agent` (Pflicht seit 08/2026).
- **Endpoints** (Stand der Mitschnitte):
  - **Schreiben:** `saveTransactionsFanout` (Antwort `{}`, ohne Versions-Echo)
  - **Weiterer Schreib-Endpoint:** `saveTransactionsMain` (u. a. für Collection-Ops; Kommando `setParent`)
  - **Lesen:**
    - **Seiten:** `loadPageChunk`, `loadCachedPageChunk`, `loadCachedPageChunkV2` und `loadPageChunkV2` funktionieren alle direkt aufgerufen. Wir nutzen `loadCachedPageChunkV2` mit `loadPageChunk` als Fallback.
    - **Records:** `syncRecordValuesSpaceInitial` (Space-Records), `syncRecordValuesMain` (User-Tabellen). Eine leere Antwort mit `fanoutData` muss der Client an `syncRecordValuesSpaceFanout` weiterreichen (Header `x-notion-cell`).
    - **Sidebar:** `getSpacesInitial`, `getSidebarSections`, `loadUserContent`
    - **Suche:** `search` (`source:"quick_find"`)
    - **Datenbanken:** `queryCollection` (Sortierung und Filter kommen serverseitig aus dem gespeicherten View)
    - **Dateien:** `getSignedFileUrls`
  - **Upload:** `getUploadSpaceFileUrl`, dann S3-Upload per **POST** (Form). Der Block wird zuerst als `embed` angelegt und danach zu `image`.
  - **Bookmarks:** `setBookmarkMetadata`; die Metadaten holt der Server.
  - Records stecken in Antworten doppelt verschachtelt (`value.value`).
- **Transaktionen:** `{requestId, transactions:[{id, spaceId, debug:{userAction}, operations:[{pointer:{table,id,spaceId}, path, command, args}]}]}`. Jede Transaktion endet mit `update last_edited_*`.
- **Batching wie Notion:** eine Transaktion pro Tastendruck, ein Request alle ~750 ms. Struktur-Aktionen gehen sofort raus.
- **Echtzeit:** Die offene Seite wird alle ~5 s und bei App-Fokus per `syncRecordValuesSpaceInitial` mit `version` abgefragt. Den WebSocket auf `msgstore-002.app.notion.com` binden wir in **P3** an; das Protokoll muss vorher mitgeschnitten werden.

### 3.4 Datenmodell & Sync
- **Lokaler Store = Notions Record-Map:** `id → Record` mit `content[]`, `parent_id/parent_table`, `version`, `alive`, `crdt_data`.
- **Text = Notion-CRDT:**
  - Items mit `[clientId, counter]`, `textInstanceId`, `searchLabel`.
  - Ops: `insertText`, `deleteText`, `splitText`, `moveTextSliceIntoBlock`, `moveTextSlice`, `addAnnotation` (`opVersion: 2`).
  - Neue Blöcke werden mit `crdt_data` und `crdt_format_version: 1` angelegt. Die `clientId` gilt pro Session.
  - **Format von `crdt_data`:** Ein Item kann mehrere Zeichen enthalten. Gelöschter Text bleibt als Tombstone mit negativer Länge stehen. Annotationen hängen am Start-Item ihres Bereichs. Kürzel: `b`, `i`, `_`, `s`, `c`, `h` (Text- und Hintergrundfarbe), `a` (Link), `p` (Seite), `u` (Person), `d` (Datum).
  - Der Lese-Renderer in P1 nutzt `properties.title`. Der Editor ab P2 arbeitet auf `crdt_data`.
- **Optimistisch:** Jede Op wird sofort lokal angewendet und landet dann in der persistenten Write-Queue. Bei einem Fehler wird zurückgerollt und über `syncRecordValues*` neu synchronisiert.
- **Struktur-Ops** behalten die ID, wo Notion das auch tut: `update {type}`, `listRemove/listAfter/listBefore`, `update {parent_id, parent_table, alive}`, `insertChildrenAfter`.
- **Stale-while-revalidate:** zuerst den Cache anzeigen, im Hintergrund aktualisieren. Zuletzt besuchte Seiten werden im Hintergrund aktualisiert; Hover in der Sidebar lädt Seiten vor.
- **Bilder:** Disk-Cache in `AppDirs`, Schlüssel = Block-ID plus Version. Signierte URLs kommen über `getSignedFileUrls`. Der Download läuft selbst.

---

## 3.5 Betrieb & Robustheit
- **Offline / Netzfehler:** Bearbeiten geht weiter. Die Ops warten in der persistenten Queue, ein Indikator zeigt „Offline – n changes pending“. Nach dem Reconnect sendet die App die Queue und synchronisiert dann. Noch nie geladene Seiten sind offline nicht verfügbar.
- **Abgelehnte Transaktion:** Die betroffenen Ops werden zurückgerollt, die Seite neu synchronisiert, ein Toast erscheint. Bei wiederholten oder unbekannten Fehlern schaltet der **Auto-Kill-Switch** die App in Read-only, mit dem Hinweis, dass sich die API geändert hat.
- **Session abgelaufen / ungültig:** Das Login-Fenster öffnet sich erneut, die Queue bleibt erhalten und wird danach gesendet.
- **Session-Erneuerung:** `token_v2` gilt 1 Jahr und wird beim Laden der Web-App erneuert. Die App speichert das Ablaufdatum beim Login und übernimmt `Set-Cookie` aus API-Antworten. **14 Tage vor Ablauf** bietet sie einen Re-Login an.
- **Notion-Signale:** Es wird **nichts** gesendet. Kein `recordPageVisit`, keine Presence, keine Telemetrie.
- **`notion-client-version`:** wird beim Start von `app.notion.com` ausgelesen und gecacht. Fallback ist ein hinterlegter Wert.
- **Logout** löscht alle lokalen Daten und den Keychain-Eintrag. Der Record-Cache ist unbegrenzt, der Bild-Cache ein LRU mit ~1 GB.

## 4. Onboarding & Workspaces

1. Login-Fenster öffnen, Cookie lesen und im Keychain ablegen. Fallback: Token einfügen.
2. Workspaces über `getSpacesInitial` laden.
3. **Workspace-Switcher** oben in der Sidebar wie in Notion. Es ist immer ein Workspace aktiv.

## 5. Shell

### 5.1 Sidebar
- Notions **echte Struktur** in der Reihenfolge aus `getSidebarSections`: Favoriten (`space_view`), Teamspaces (`joined_teams`, `team.team_pages`), Private (`space_view`). **Kein „Shared“-Bereich.**
- Kinder werden über `content`-Arrays geladen, lazy beim Aufklappen, mit Prefetch und Cache in SQLite.
- „+“ beim Hover legt eine Unterseite an. Das Kontextmenü bietet Archivieren mit Undo-Toast.

### 5.2 Tabs
- Jeder Tab hat seine eigene History: ⌘[ / ⌘].
- ⌘T öffnet einen neuen Tab mit Suche, ⌘W schliesst ihn, ⌘-Klick öffnet die Seite in einem neuen Tab.
- Tabs, History und Scrollposition bleiben nach einem Neustart erhalten.

### 5.3 Suche (⌘P, wie Notion; ⌘K bleibt „Link einfügen“)
- Sofortiger lokaler Fuzzy-Match über gecachte Titel.
- Parallel interne `search` (`BlocksInSpace`, Volltext) mit Debounce über `rune::Latest`.

---

## 6. Editor-Architektur (eigener Editor)

- **Dokumentmodell:** Blockbaum aus der Record-Map. Selektion: `DocSel::Text{anchor:(block,byte), focus:(block,byte)} | DocSel::Blocks(Vec<id>)`.
- **Engine pro Block:** `rune-edit::TextEdit` als **headless** Engine für Wort- und Graphem-Bewegung, IME-Zustand, Marks und HTML-Paste. Sie wird mit dem eigenen Layout gespeist. Struktur-Tasten und Undo (⌘Z, ⌘⇧Z) werden **vor** der Engine abgefangen; die Historie von `TextEdit` wird umgangen.
- **Layout:**
  - Die App berechnet pro Block ein `Layout` über das `TextSystem` der Runtime (P1) mit **identischen Eingaben** wie das gemalte `rich()`-Element: Text, Spans, Style, Scale, feste Breite.
  - Cache-Schlüssel: `(text_hash, spans, style, width_px, scale, font_epoch)`.
  - Aus dem Layout kommen synchron Caret, Hit-Test, `move_line` mit Zielspalte und `range_boxes`.
- **Rendering:**
  - `virtual_rows` mit einem `rich()`-Element pro Block, gemalt von der Runtime.
  - Selektion über `text_highlights` oder Rechteck-Overlays; Caret als absolutes Element mit Blinken über `looping`; IME-Preedit mit Unterstreichung.
  - Nicht-Text-Blöcke (Bilder, Divider, Tabellen) sind normale Elemente.
- **Input:**
  - Ein fokussierbares Dokument-Element mit `on_key`, `on_paste_content`, `on_drag` (`drag_threshold(0)`, `Drag.clicks`) und `Cursor::Text`.
  - `App::on_ime` und `.ime_cursor()` am Caret.
- **Virtualisierung in V1:** Für nicht gemountete Blöcke rechnet die App die Geometrie selbst (↑/↓, Ausdehnung der Selektion).
- **Systemfunktionen in V1:** IME (Dead Keys, ⌥u, CJK), Drag-Markieren über Blöcke, Autoscroll beim Ziehen (Poll mit `wake_after` und `scroll_to_y`), Doppelklick (Wort) und Dreifachklick (Block).
- **Nicht in V1:** Rechtschreibprüfung, Text-Kontextmenü, VoiceOver, RTL/BiDi-Feinschliff.

---

## 7. Editor-Verhalten (exakt wie beobachtet)

Notion ist die Referenz, auch bei Eigenheiten. Ausnahme sind offensichtliche Bugs. Jede Aktion erzeugt dieselben Ops wie der Web-Client (`debug.userAction` analog).

### 7.1 Caret & Navigation
- **↑/↓:** zeilenweise durch umbrochenen Text. An der ersten oder letzten Zeile geht es in den Nachbarblock. Die **Zielspalte bleibt erhalten**, auch über kürzere und leere Blöcke (Beispiel: ↓↓↓ und dann ↑↑↑ landet wieder auf derselben Spalte).
- **←/→ am Blockrand** wechselt in den Nachbarblock.
- **Wort- und Zeilensprünge:** ⌥←/→ und ⌘←/→ nach macOS-Standard, ⌘↑/↓ an Seitenanfang bzw. -ende.
- **Titel ↔ erster Block:** Enter im Titel teilt in den ersten Block, ↓ und ↑ wechseln zwischen beiden, Backspace im leeren ersten Block springt in den Titel.
- Kinder eingeklappter Toggles werden übersprungen.

### 7.2 Enter
- **Split am Caret** mit `splitText` und `moveTextSliceIntoBlock`; der neue Block bekommt eine eigene `textInstanceId`.
- **Typ des neuen Blocks:** Listen und To-dos behalten den Typ (To-do nicht abgehakt). Nach Heading oder Quote entsteht `text`.
- **Offener Toggle:** Enter legt den neuen Block als erstes Kind an (`listBefore`).
- **Leeres Bullet, Numbered oder To-do:** wird zu `text`, die ID bleibt.
- **Shift+Enter:** weicher Umbruch. Im Code-Block ist Enter immer ein Umbruch.

### 7.3 Backspace / Delete
- **Am Anfang von Liste, To-do, Toggle oder Quote:** erst `update {type:"text"}`, die ID bleibt.
- **Am Anfang von Heading oder Text:** **direkter Merge** in den vorherigen Block (`moveTextSlice`, `alive:false`, `listRemove`). Kinder werden umgehängt.
- **Leeres Heading:** Der Block wird gelöscht, der Caret springt ans Ende des vorherigen Blocks.
- **Vorgänger ist kein Textblock:** Dieser wird als Block ausgewählt.
- **Delete am Blockende:** zieht den nächsten Block heran.

### 7.4 Einrücken & Verschieben
- **Tab:** Der Block wird letztes Kind des vorherigen Geschwisters. **Shift+Tab:** Der Block wird nach dem alten Parent eingefügt. Die ID bleibt in beiden Fällen. Funktioniert auch bei Mehrfachauswahl.
- **⌘⇧↑/↓** verschiebt **in Dokumentreihenfolge**: Ein Listeneintrag unter einem anderen wird dessen Kind. Beides funktioniert im Text- und im Blockmodus.
- **⌘D** dupliziert die Selektion bzw. den aktuellen Block (`copy_indicator`, `insertChildrenAfter`, Text mit neuer clientId).
- **Drag-Handle ⋮⋮** beim Hover, Drag mit blauer Drop-Linie:
  - obere bzw. untere Hälfte = davor bzw. danach
  - x-Offset nach rechts = als Kind einfügen
  - Autoscroll am Rand
  - Klick auf ⋮⋮ öffnet das Blockmenü: Turn into, Color, Duplicate, Delete
- **„+“ beim Hover:** legt einen neuen Block darunter an und öffnet das Slash-Menü.

### 7.5 Auswahl
- **Text über Blockgrenzen** per Shift+Pfeile und Maus-Drag, mit Autoscroll.
- Zieht man aus einem Block heraus oder über einen Nicht-Text-Block, wird daraus eine **Blockauswahl** (blaue Halos).
- **Esc:** Blockauswahl des aktuellen Blocks. Im Blockmodus:
  - ↑/↓ verschiebt die Auswahl, Shift+↑/↓ erweitert sie.
  - Shift+Klick wählt einen Bereich, ⌘⇧+Klick schaltet einzelne Blöcke um.
  - Backspace löscht; danach ist kein Caret aktiv.
  - Tippen ersetzt die Auswahl.
  - Enter startet wieder das Bearbeiten.
- **⌘A:** 1× = Text des Blocks, 2× = alle Top-Level-Blöcke. Ein 3. Mal ändert nichts.
- **Doppelklick** wählt ein Wort, **Dreifachklick** den Block-Text.
- Ein ausgewählter Parent schliesst seine Kinder ein.

### 7.6 Markdown-Shortcuts (ID bleibt; Präfix erst als Text gesendet, dann `deleteText` + `update {type}`)
- **Am Blockanfang:**
  - `#`, `##`, `###` + Leerzeichen → H1/H2/H3
  - `-`, `*`, `+` + Leerzeichen → Bullet
  - `1.`, `a.`, `i.` + Leerzeichen → Numbered (`format.list_start_index:null`)
  - `[]` → To-do
  - `>` + Leerzeichen → **Toggle**; in einer Überschrift H1–H4 macht `>` + Leerzeichen daraus eine **Toggle-Überschrift** (`format.toggleable`)
  - `"` + Leerzeichen → Quote (der Smart Quote kommt zuerst)
  - `---` → Divider (`--` wird zuvor zu `—`). Danach wird automatisch ein leerer Textblock angelegt.
  - `\`\`\`` → Code (Sprachwahl)
- **Inline:** `**x**` fett, `*x*` bzw. `_x_` kursiv, `\`x\`` Code, `~x~` durchgestrichen. Ein ⌘Z direkt danach macht nur die Umwandlung rückgängig.
- **Typografie:** `<-` → `←`, `->` → `→`, `<-` + `>` → `↔`, `=>` → `⇒`, `<=` → `≤`, `>=` → `≥`, `!=` → `≠`, `--` → `—`, `...` → `…`, gerade → typografische Anführungszeichen (wie beobachtet, N4). `(c)`, `(r)`, `(tm)` und `~=` bleiben stehen. Nicht in Code-Blöcken und Inline-Code. ⌘Z direkt danach stellt die getippten Zeichen wieder her.

### 7.7 Slash-Menü
- `/` öffnet das Menü am Caret, es filtert fuzzy (inkl. Aliasse wie `/h2`, `/todo`, `/bullet` …). Navigation mit ↑/↓, Enter oder Tab übernimmt, Esc lässt `/` stehen. Ohne Treffer nach einigen Zeichen schliesst es sich.
- **Auf einem leeren Block:** `deleteText`, dann ein **neuer Block mit neuer ID**; der alte bekommt `alive:false` (wie beobachtet).
- **Einträge:** Text, H1–H4, Bullet, Numbered, To-do, Toggle, Toggle heading 1–4, Synced block, Quote, Code, Callout, Divider, **Page**. Nach `/page` navigiert die App in die neue Unterseite.
- **⌘⌥0–9** wandelt den Typ um: 0 Text, 1–3 H1–H3, 4 To-do, 5 Bullet, 6 Numbered, 7 Toggle, 8 Code, 9 Page.

### 7.8 Inline-Formatierung
- Die **Toolbar** erscheint über der Selektion: Turn into, B/I/U/S, Code, Link, Color.
- **Shortcuts:** ⌘B, ⌘I, ⌘U, ⌘⇧S, ⌘E, ⌘K (Link), ⌘⇧H (zuletzt genutzte Farbe).
- Umgesetzt mit `addAnnotation`: `b`, `i`, `_`, `s`, `c`, `a`, `h` (Text- und Hintergrundfarben).

### 7.9 Mentions & Picker
- **`@`:** Seiten, Personen und Datum (einfache natürliche Sprache wie today, tomorrow oder ein konkretes Datum). Reminder gibt es nicht.
- **`[[`** erzeugt ebenfalls eine Inline-Page-Mention: `deleteText`, dann `insertText "‣"` und `addAnnotation ["p", pageId, spaceId]`.
- Mentions werden als atomare Pills dargestellt.
- **`:`** öffnet den Emoji-Picker.
- Alle Popups funktionieren wie das Slash-Menü (Filter, ↑/↓, Enter, Esc).

### 7.10 Block-Aktionen
- **⌘Enter:** To-do abhaken bzw. Toggle auf- und zuklappen bzw. Seite öffnen.
- Der Toggle-Zustand wird **lokal pro Nutzer** gespeichert.
- **Nummerierung:** Sie wird aus aufeinanderfolgenden Geschwistern abgeleitet, pro Ebene als 1. → a. → i.

### 7.11 Copy / Paste
- **Kopieren** über mehrere Blöcke: `text/plain` (Markdown) und `text/html`.
- **Einfügen:** Mehrzeiliger Text bzw. Markdown wird in Blöcke zerlegt (Headings, Listen, Code), HTML wird semantisch umgesetzt.
- **⌘⇧V** fügt ohne Formatierung ein.
- **URL über markiertem Text** wird zum Link. **URL in einem leeren Block** öffnet das Menü Mention / Bookmark / Embed / URL.
- **Bilder einfügen und hochladen:** `getUploadFileUrl`, S3-Upload, danach `properties.source`. Gilt auch für Paste und Drop von Dateien.

### 7.12 Undo / Redo
- **Lokal pro Nutzer.** Der Stack besteht aus inversen Ops (`revisionActions.performUndoRedoRevisionTransaction`).
- **Zeitbasierte Gruppen** von ~750 ms, passend zu den Netzwerk-Batches.
- Struktur-Aktionen sind jeweils ein eigener Schritt. Selektion und Caret werden mit wiederhergestellt.

### 7.13 Placeholder (exakt)
| Block | Fokussiert | Unfokussiert |
|---|---|---|
| Text | „Press / to insert blocks“ | – |
| H1/H2/H3 | „Heading 1/2/3“ | „Heading 1/2/3“ |
| Bullet/Numbered | „List“ | „List“ |
| To-do | „Type @ to assign or add a due date“ | – |
| Toggle | „Toggle“ (+ „Empty toggle. Click or drop blocks inside.“) | „Toggle“ |
| Quote | „Empty quote“ | „Empty quote“ |
| Titel | „New page“ | „New page“ |

### 7.14 Seitenkopf
- **Titel:** editierbar, ebenfalls als CRDT.
- **Icon:** wie Notion 78 pt über dem Titel (Emoji, Bild-URL, Notion-`/icons/…`, Upload). Ohne Icon erscheint beim Hovern „Add icon“ (setzt ein zufälliges Emoji). Ein Klick aufs Icon öffnet den Picker: Tabs „Emoji“ (Filter nach Name/Shortcode, Recent, Notions Kategorien, Random), „Icons“ (Notions eigene Icons `/icons/<name>_<farbe>.svg` in zehn Farben, Filter, Recent, Random; im Dark Mode lädt die App `?mode=dark` wie Notion) und „Link“ (Bild-URL), dazu „Remove“. Gespeichert als `format.page_icon` (`update` auf `["format"]`, `pageActions.setIcon`), mit Undo; Sidebar, Tabs, Breadcrumbs und Seitenlinks zeigen dasselbe Icon.
- **Cover:** wird nur berücksichtigt (Abstand), nicht gezeichnet. Properties von DB-Einträgen stehen read-only über dem Inhalt.

### 7.15 Weitere Blocktypen (Anzeige)
- **Einfache Tabellen** (`table`): read-only.
- **Bookmarks und Embeds:** als Karte (Titel, URL, Favicon). Ein Klick öffnet sie im Browser.
- **Dateien, PDF, Video:** als Karte. Ein Klick öffnet sie im Browser bzw. mit dem System.
- **Spalten** (`column_list`) und **Equations** (Block und inline): Platzhalter „Open in Notion“.
- **Callout** (N1): Radius 10 px, Padding 12 px, Icon-Box 24 px (Emoji 21.6 px, 7.5 px nach unten versetzt), 8 px bis zum Text. Standard-Callout (grau) im helleren Notion-Grau, farbige mit der Hintergrundfarbe, textfarbige transparent mit 1-px-Rahmen. `/callout` legt wie Notion `callout_version: 2` mit leerem Kind-Textblock, `💡` und `gray_background` an.
- **Synced Blocks** (N2): Original = `transclusion_container` (Kinder im `content`), Kopie = `transclusion_reference` mit `format.transclusion_reference_pointer`. Die App lädt das Original und seine Kinder per `syncRecordValues` nach und zeigt sie in der Kopie an. Bearbeiten wirkt immer auf die Blöcke des Originals. Beim Hovern oder Bearbeiten: orangefarbener 2-px-Rahmen mit Label „Original“ bzw. „Synced“. `/synced` legt ein Original mit leerem Textblock an. „Copy and sync“ und „Unsync“ fehlen noch.

### 7.16 Nicht unterstützte Inhalte
- Unbekannte Blocktypen erscheinen als Platzhalter mit „Open in Notion“ (Link auf `app.notion.com`).
- Annotationen, die wir nicht abbilden (z. B. Equations), bleiben im CRDT unangetastet. Blöcke, die sie enthalten, sind gesperrt.

---

## 8. Datenbanken

- Gespeicherte **Table-Views** (`collection_view`) erscheinen als View-Tabs wie in Notion, mit Filter, Sortierung und Spalten aus dem View über `queryCollection`.
- Views, die keine Tabellen sind, zeigt die App als Tabelle mit einem Hinweis.
- **Sortierung/Filter:** gespeicherte View-Konfiguration bleibt unverändert; Server-Reihenfolge aus `collection_group_results.blockIds`, optimistische Änderungen mit dem gespeicherten Sort-Comparator und `page_sort` als Tie-break.
- **Properties:** Title, Text, Number, Select, Multi-Select, Status, Date, Checkbox, URL, Person. Alles andere erscheint als Text.
- **Zeilen:** Titel-Klick bearbeitet inline; separater Open-Button öffnet die Seite (⌘-Klick im neuen Tab). Blue New erstellt eine leere Seite und öffnet sie mit fokussiertem Titel im neuen Tab. „+ New page“ bearbeitet den neuen Titel direkt in der Tabelle. Kontextmenü: New tab, Copy link, Duplicate, Move to Trash mit Undo. Keine Peeks. Inline-DBs verwenden dieselben Interaktionen.

## 9. Seiten anlegen & löschen
- **Anlegen:** „+“ in der Sidebar, ⌘N (Unterseite der aktuellen Seite), `/page` oder „New entry“ in DBs. Private Top-Level-Seiten gehen über `moveToPrivate`.
- **Archivieren:** über das Kontextmenü in der Sidebar, mit Undo-Toast.

## 10. Testbett
- **„Notion Rune Lab“** (privat, mit der Unterseite „Lab Child“) bleibt als Testbett für Mitschnitte und End-to-End-Tests der App.
- **Fixtures** liegen geschwärzt in `fixtures/notion-capture/`:
  - Token, User-ID, Space-ID und E-Mail sind ersetzt.
  - `<R>` steht für die User-ID **oder** einen kurzen Literalwert, den browse redigiert hat.

## 11. Nicht in V1
Board-, Kalender- und Gallery-Ansichten · Bearbeiten von DB-Properties · Bearbeiten des Covers · Icon-Upload · Kommentare · Spalten-Layout · Equations · Seitenformat (Font, Small text, Full width) · Spalten per Drag · ⌥-Drag zum Duplizieren · ⌘/-Aktionsmenü · Marquee-Select vom Rand · ⌘⌥T · Reminder-Mentions · WebSocket-Echtzeit (P3) · Sidebar-Bereich „Shared“ · Rechtschreibprüfung · Text-Kontextmenü · VoiceOver · RTL · Signierung, Notarisierung, Auto-Update · AI-Funktionen.
