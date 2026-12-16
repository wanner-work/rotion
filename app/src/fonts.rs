//! Load the editor's system faces before showing cached pages. Rune otherwise resolves
//! named system fonts asynchronously in live windows, briefly drawing fallback metrics.

pub fn prepare_editor_fonts() {
    static READY: std::sync::Once = std::sync::Once::new();
    READY.call_once(|| {
        for path in EDITOR_FONTS {
            match std::fs::read(path) {
                Ok(bytes) => { rune::text::add_font(bytes); }
                Err(error) => log::warn!("Could not preload editor font {path}: {error}"),
            }
        }
    });
}

// The mono italic face shares .SF NS Mono's family metadata and shadows the upright
// face in Parley's query, making all code italic. Load only the upright mono face;
// Parley synthesises oblique mono where an italic mono span really asks for it.
const EDITOR_FONTS: &[&str] = &[
    "/System/Library/Fonts/SFNS.ttf",
    "/System/Library/Fonts/SFNSItalic.ttf",
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/Supplemental/Georgia.ttf",
    "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
    "/System/Library/Fonts/Supplemental/Georgia Italic.ttf",
    "/System/Library/Fonts/Supplemental/Georgia Bold Italic.ttf",
];

#[cfg(test)]
mod tests {
    #[test]
    fn editor_faces_are_registered_before_pages_and_only_once() {
        super::prepare_editor_fonts();
        let epoch = rune::text::font_epoch();
        super::prepare_editor_fonts();
        assert_eq!(rune::text::font_epoch(), epoch);
        for path in super::EDITOR_FONTS {
            let families = rune::text::add_font(std::fs::read(path).expect("macOS editor font"));
            assert!(!families.is_empty(), "{path} must register a font family");
        }
        assert_eq!(rune::text::font_epoch(), epoch, "all faces were already registered");
    }
}
