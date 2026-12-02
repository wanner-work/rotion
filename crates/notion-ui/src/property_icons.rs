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
