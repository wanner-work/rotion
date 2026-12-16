//! Preview pictures for file blocks: the first page of a PDF with CoreGraphics, and the
//! first page, slide or sheet of other files with macOS Quick Look.
#![allow(unsafe_code)]
use std::path::Path;
use std::time::Duration;

use block2::RcBlock;
use objc2::AllocAnyThread;
use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, CGPDFBox, CGPDFDocument, CGPDFPage,
};
use objc2_foundation::{NSURL, NSString};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes, QLThumbnailGenerator,
    QLThumbnailRepresentation, QLThumbnailRepresentationType,
};

/// Width in pixels previews are drawn at: the text column's width at 2×.
pub const PREVIEW_PX: u32 = 1440;

/// Tallest page drawn, as height per width: a longer page is cut at the bottom (the block
/// shows only its top anyway).
const MAX_ASPECT: f64 = 1.6;
/// How long a Quick Look thumbnail may take before the block keeps its plain line.
const QUICK_LOOK_TIMEOUT: Duration = Duration::from_secs(15);

/// `pdfpage-<block>@`: every cached first page of a PDF block starts with it.
pub fn pdf_disk_prefix(block_id: &str) -> String {
    format!("pdfpage-{block_id}@")
}
/// The disk cache key of a PDF block's first page (and the width it was drawn at, so a sharper
/// drawing replaces an older one).
pub fn pdf_disk_key(block_id: &str, source: &str) -> String {
    let hash = blake3::hash(format!("{}@{PREVIEW_PX}", crate::image_blocks::stable_id(source)).as_bytes()).to_hex();
    format!("{}{}", pdf_disk_prefix(block_id), &hash[..24])
}
/// `filepreview-<block>@`: every cached Quick Look preview of a file or video block starts with it.
pub fn preview_disk_prefix(block_id: &str) -> String {
    format!("filepreview-{block_id}@")
}
/// The disk cache key of a file block's Quick Look preview (the block and its file id).
pub fn preview_disk_key(block_id: &str, source: &str) -> String {
    let hash = blake3::hash(format!("{}@{PREVIEW_PX}", crate::image_blocks::stable_id(source)).as_bytes()).to_hex();
    format!("{}{}", preview_disk_prefix(block_id), &hash[..24])
}

/// The first page of `pdf`, `width_px` wide on white, as a PNG; `None` when it isn't a PDF,
/// it is locked or has no pages.
pub fn first_page_png(pdf: &[u8], width_px: u32) -> Option<Vec<u8>> {
    let (width, height, rgba) = first_page_rgba(pdf, width_px)?;
    encode_png(width, height, &rgba)
}

fn first_page_rgba(pdf: &[u8], width_px: u32) -> Option<(u32, u32, Vec<u8>)> {
    if !pdf.starts_with(b"%PDF") && !pdf[..pdf.len().min(1024)].windows(4).any(|w| w == b"%PDF") {
        return None;
    }
    // SAFETY: the pointer and length describe `pdf`, which CFDataCreate copies.
    let data = unsafe { CFData::new(None, pdf.as_ptr(), pdf.len() as _) }?;
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let document = CGPDFDocument::with_provider(Some(&provider))?;
    if !CGPDFDocument::is_unlocked(Some(&document)) || CGPDFDocument::number_of_pages(Some(&document)) == 0 {
        return None;
    }
    let page = CGPDFDocument::page(Some(&document), 1)?;
    let mut size = CGPDFPage::box_rect(Some(&page), CGPDFBox::CropBox).size;
    if CGPDFPage::rotation_angle(Some(&page)).rem_euclid(180) == 90 {
        size = CGSize::new(size.height, size.width);
    }
    if !(size.width > 1.0 && size.height > 1.0) {
        return None;
    }
    let width = f64::from(width_px.clamp(64, 2048));
    let full_height = (width * size.height / size.width).round();
    let height = full_height.min((width * MAX_ASPECT).round()).max(1.0);
    let (w, h) = (width as usize, height as usize);
    let mut pixels = vec![0u8; w * h * 4];
    let space = CGColorSpace::with_name(Some(unsafe { objc2_core_graphics::kCGColorSpaceSRGB }))?;
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: `pixels` holds h rows of w * 4 bytes and outlives the context.
    let context = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&space), info) }?;
    draw(&context, &page, width, height, full_height);
    drop(context);
    Some((w as u32, h as u32, pixels))
}

fn draw(context: &CGContext, page: &CGPDFPage, width: f64, height: f64, full_height: f64) {
    let c = Some(context);
    CGContext::set_rgb_fill_color(c, 1.0, 1.0, 1.0, 1.0);
    CGContext::fill_rect(c, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, height)));
    CGContext::set_interpolation_quality(c, CGInterpolationQuality::High);
    // The page's top at the bitmap's top: a cut page loses its bottom.
    CGContext::translate_ctm(c, 0.0, height - full_height);
    let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, full_height));
    let transform = CGPDFPage::drawing_transform(Some(page), CGPDFBox::CropBox, rect, 0, true);
    // `drawing_transform` never scales up; scale small pages to the width ourselves.
    let fitted = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox).size;
    let rotated = CGPDFPage::rotation_angle(Some(page)).rem_euclid(180) == 90;
    let page_width = if rotated { fitted.height } else { fitted.width };
    let scale = width / page_width.max(1.0);
    if scale > 1.0 {
        CGContext::scale_ctm(c, scale, scale);
        let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width / scale, full_height / scale));
        CGContext::concat_ctm(c, CGPDFPage::drawing_transform(Some(page), CGPDFBox::CropBox, rect, 0, true));
    } else {
        CGContext::concat_ctm(c, transform);
    }
    CGContext::draw_pdf_page(c, Some(page));
}

/// A Quick Look thumbnail (a real page/slide/sheet/frame, never the generic file icon) of
/// the file at `path`, about `width_px` wide, as a PNG. Waits at most
/// `QUICK_LOOK_TIMEOUT` for the asynchronous generator.
pub fn quick_look_png(path: &Path, width_px: u32) -> Option<Vec<u8>> {
    let width = f64::from(width_px.clamp(64, 4096));
    // Request at 2× (screen scale); the requested box is the text column at 2×.
    let points = CGSize::new(width / 2.0, (width / 2.0) * 1024.0 / 720.0);
    let (tx, rx) = crossbeam_channel::bounded(1);
    // SAFETY: the URL and request live until the generator has copied them; the completion
    // handler is retained by Quick Look and sends at most once.
    unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let request = QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
            QLThumbnailGenerationRequest::alloc(),
            &url,
            points,
            2.0,
            QLThumbnailGenerationRequestRepresentationTypes::Thumbnail,
        );
        let handler = RcBlock::new(move |representation: *mut QLThumbnailRepresentation, _error: *mut objc2_foundation::NSError| {
            let png = if representation.is_null() {
                None
            } else {
                let representation = &*representation;
                // Icon and low-quality fallbacks are not a preview of the document.
                if representation.r#type() == QLThumbnailRepresentationType::Thumbnail {
                    let image = representation.CGImage();
                    image_png(&image)
                } else {
                    None
                }
            };
            let _ = tx.send(png);
        });
        QLThumbnailGenerator::sharedGenerator().generateBestRepresentationForRequest_completionHandler(&request, &handler);
    }
    rx.recv_timeout(QUICK_LOOK_TIMEOUT).ok().flatten()
}

/// Draws a CGImage into an sRGB RGBA bitmap and encodes it as PNG.
fn image_png(image: &CGImage) -> Option<Vec<u8>> {
    let w = CGImage::width(Some(image));
    let h = CGImage::height(Some(image));
    if w == 0 || h == 0 {
        return None;
    }
    let (w, h) = (w.min(4096), h.min(4096));
    let mut pixels = vec![0u8; w * h * 4];
    let space = CGColorSpace::with_name(Some(unsafe { objc2_core_graphics::kCGColorSpaceSRGB }))?;
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: `pixels` holds h rows of w * 4 bytes and outlives the context.
    let context = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&space), info) }?;
    CGContext::draw_image(
        Some(&context),
        CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)),
        Some(image),
    );
    drop(context);
    encode_png(w as u32, h as u32, &pixels)
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF (200 × 100 pt) with a black square in its top left corner.
    fn sample() -> Vec<u8> {
        let content = b"0 0 0 rg 0 50 50 50 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), std::str::from_utf8(content).unwrap()),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        pdf
    }

    #[test]
    fn renders_the_first_page_top_first() {
        let (w, h, rgba) = first_page_rgba(&sample(), 400).expect("rendered");
        assert_eq!((w, h), (400, 200));
        let at = |x: usize, y: usize| &rgba[(y * w as usize + x) * 4..][..4];
        // The square sits top left (rows run top first), the rest is white paper.
        assert_eq!(at(10, 10), &[0, 0, 0, 255]);
        assert_eq!(at(300, 150), &[255, 255, 255, 255]);
        assert!(first_page_png(&sample(), 400).is_some_and(|png| png.starts_with(b"\x89PNG")));
        assert!(first_page_rgba(b"not a pdf", 400).is_none());
    }

    #[test]
    fn preview_keys_name_the_block_and_ignore_the_signature() {
        let a = "https://prod-files-secure.s3.us-west-2.amazonaws.com/s/file-1/deck.pptx?X-Amz-Signature=aaa";
        let b = "https://prod-files-secure.s3.us-west-2.amazonaws.com/s/file-1/deck.pptx?X-Amz-Signature=bbb";
        assert_eq!(preview_disk_key("b1", a), preview_disk_key("b1", b));
        assert!(preview_disk_key("b1", a).starts_with("filepreview-b1@"));
        assert_ne!(preview_disk_key("b1", a), preview_disk_key("b2", a));
        assert_ne!(preview_disk_key("b1", "attachment:f1:a.pptx"), preview_disk_key("b1", "attachment:f2:a.pptx"));
        assert_eq!(preview_disk_key("b1", "attachment:f1:a.pptx"), preview_disk_key("b1", "attachment:f1:renamed.pptx"));
        // A PDF keeps its own `pdfpage-` cache.
        assert!(pdf_disk_key("b1", "attachment:f1:report.pdf").starts_with("pdfpage-b1@"));
        assert_ne!(pdf_disk_key("b1", "attachment:f1:report.pdf"), pdf_disk_key("b2", "attachment:f1:report.pdf"));
    }

    /// Real Quick Look thumbnails of the test files (not part of the normal test run):
    /// `ROTION_PREVIEW_FIXTURES=<folder> ROTION_PREVIEW_OUT=<folder> cargo test -p rotion quick_look_real -- --ignored`.
    #[test]
    #[ignore]
    fn quick_look_real_files() {
        let dir = std::path::PathBuf::from(std::env::var("ROTION_PREVIEW_FIXTURES").expect("ROTION_PREVIEW_FIXTURES"));
        let out = std::path::PathBuf::from(std::env::var("ROTION_PREVIEW_OUT").expect("ROTION_PREVIEW_OUT"));
        std::fs::create_dir_all(&out).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort();
        assert!(!names.is_empty(), "no fixture files in {}", dir.display());
        for name in names {
            let path = dir.join(&name);
            let png = quick_look_png(&path, PREVIEW_PX);
            eprintln!("{name}: {:?} bytes", png.as_ref().map(Vec::len));
            if let Some(png) = png {
                assert!(png.starts_with(b"\x89PNG"));
                let file = out.join(format!("{}.png", name.replace(' ', "_")));
                std::fs::write(file, png).unwrap();
            }
        }
    }
}
