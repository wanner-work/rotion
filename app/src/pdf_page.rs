//! The first page of a PDF as a picture (CoreGraphics), for the preview in PDF blocks.
#![allow(unsafe_code)]
use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, CGPDFBox, CGPDFDocument, CGPDFPage,
};

/// Tallest page drawn, as height per width: a longer page is cut at the bottom (the block
/// shows only its top anyway).
const MAX_ASPECT: f64 = 1.6;

/// The first page of `pdf`, `width_px` wide on white, as a PNG; `None` when it isn't a PDF,
/// it is locked or has no pages.
pub fn first_page_png(pdf: &[u8], width_px: u32) -> Option<Vec<u8>> {
    let (width, height, rgba) = first_page_rgba(pdf, width_px)?;
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(png)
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
}