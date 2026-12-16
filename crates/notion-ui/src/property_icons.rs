//! Compact property-type icons (24-point grid, consistent with the Lucide chrome).
use rune::Icon;
macro_rules! property_icon {
    ($name:ident, $body:literal) => {
        pub static $name: Icon = Icon { name: stringify!($name), view: 24.0, body: concat!(
            r#"<g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>") };
    }
}
property_icon!(HASH, r#"<path d="m9 3-4 18M19 3l-4 18M3 8h18M2 16h18"/>"#);
property_icon!(SIGMA, r#"<path d="M19 4H5l8 8-8 8h14"/>"#);
property_icon!(
    CLOCK,
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#
);
property_icon!(
    CIRCLE_DOWN,
    r#"<circle cx="12" cy="12" r="9"/><path d="m8 10 4 4 4-4"/>"#
);
property_icon!(TEXT_LINES, r#"<path d="M4 5h16M4 10h16M4 15h16M4 20h10"/>"#);
property_icon!(
    BURST,
    r#"<path d="m12 2 2.2 3.7 4.3-.4-.4 4.3L22 12l-3.9 2.4.4 4.3-4.3-.4L12 22l-2.2-3.7-4.3.4.4-4.3L2 12l3.9-2.4-.4-4.3 4.3.4Z"/><circle cx="12" cy="12" r="2"/>"#
);
property_icon!(
    PHONE,
    r#"<path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6A19.79 19.79 0 0 1 2.12 4.18 2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72c.13.96.36 1.9.7 2.81a2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45c.91.34 1.85.57 2.81.7A2 2 0 0 1 22 16.92z"/>"#
);
property_icon!(
    MULTI_SELECT,
    r#"<path d="M4 6h.01M4 12h.01M4 18h.01M8 6h12M8 12h12M8 18h12"/>"#
);
property_icon!(
    ROLLUP,
    r#"<circle cx="10" cy="10" r="6.5"/><path d="m15 15 5.5 5.5"/><path d="M7 8h6M7 11h4"/>"#
);
property_icon!(RELATION, r#"<path d="M7 17 17 7"/><path d="M8 7h9v9"/>"#);
