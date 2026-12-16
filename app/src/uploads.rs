//! Local file drops use Notion's presigned S3 POST upload off the UI thread.
use crate::state::{AppEvent, AppState};
use rune::Tx;
use std::{io::Read, path::PathBuf};

const MAX_UPLOAD: u64 = 512 * 1024 * 1024;

fn file_type(path: &std::path::Path) -> (&'static str, &'static str) {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => ("image/png", "image"),
        "jpg" | "jpeg" => ("image/jpeg", "image"),
        "gif" => ("image/gif", "image"),
        "webp" => ("image/webp", "image"),
        "svg" => ("image/svg+xml", "image"),
        "avif" => ("image/avif", "image"),
        "bmp" => ("image/bmp", "image"),
        "tif" | "tiff" => ("image/tiff", "image"),
        "pdf" => ("application/pdf", "pdf"),
        "mp4" => ("video/mp4", "video"),
        "mov" => ("video/quicktime", "video"),
        "m4v" => ("video/x-m4v", "video"),
        "webm" => ("video/webm", "video"),
        "mkv" => ("video/x-matroska", "video"),
        "mp3" => ("audio/mpeg", "audio"),
        "m4a" => ("audio/mp4", "audio"),
        "wav" => ("audio/wav", "audio"),
        "aac" => ("audio/aac", "audio"),
        "ogg" => ("audio/ogg", "audio"),
        "flac" => ("audio/flac", "audio"),
        "pptx" => ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "file"),
        "ppt" => ("application/vnd.ms-powerpoint", "file"),
        "key" => ("application/vnd.apple.keynote", "file"),
        "docx" => ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "file"),
        "doc" => ("application/msword", "file"),
        "pages" => ("application/vnd.apple.pages", "file"),
        "rtf" => ("application/rtf", "file"),
        "xlsx" => ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "file"),
        "xls" => ("application/vnd.ms-excel", "file"),
        "numbers" => ("application/vnd.apple.numbers", "file"),
        "csv" => ("text/csv", "file"),
        "txt" | "md" => ("text/plain", "file"),
        "html" | "htm" => ("text/html", "file"),
        "zip" => ("application/zip", "file"),
        _ => ("application/octet-stream", "file"),
    }
}

/// An upload failure in words, with Notion's or the storage's own reason when it gave one
/// (a bare "http 400" does not say which step failed or why).
fn upload_error(step: &str, error: &notion_api::Error) -> String {
    let detail = error.rejection_message().or_else(|| match error {
        notion_api::Error::Http { body, .. } => xml_text(body, "Message").or_else(|| xml_text(body, "Code")),
        _ => None,
    });
    match detail {
        Some(detail) => format!("{step}: {error} ({detail})"),
        None => format!("{step}: {error}"),
    }
}

/// The text of the first `<tag>` element of an S3 XML error body.
fn xml_text(body: &str, tag: &str) -> Option<String> {
    let start = body.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = start + body[start..].find(&format!("</{tag}>"))?;
    Some(body[start..end].trim().to_owned()).filter(|text| !text.is_empty())
}

impl AppState {
    pub(crate) fn attachment_failed(&mut self, block: &str, tx: &mut Tx) {
        // A page cover's "block" is the page itself: never write upload status into its format.
        if self.records.block(block).is_some_and(|b| b.block_type() == "page") {
            return;
        }
        if let Ok(action) =
            notion_model::actions::fail_attachment(&self.records, &self.edit_context(), block)
        {
            let _ = self.apply_action(&action, tx);
            self.blocks_changed(&[block.to_owned()]);
        }
    }

    /// Start the uploads whose blocks Notion knows by now; fail those whose creation it
    /// rejected (`rejected`: records of rejected writes).
    pub(crate) fn resume_uploads(&mut self, rejected: &[(String, String)], tx: &mut Tx) {
        if self.waiting_uploads.is_empty() {
            return;
        }
        for (block, path) in std::mem::take(&mut self.waiting_uploads) {
            if rejected.iter().any(|(table, id)| table == "block" && *id == block) {
                self.attachment_failed(&block, tx);
                self.error("Upload", "Notion did not accept the new file block", tx);
            } else {
                self.upload_attachment(block, path, tx);
            }
        }
    }

    pub(crate) fn upload_attachment(&mut self, block: String, path: PathBuf, tx: &mut Tx) {
        if self.read_only() {
            return;
        }
        // A pasted or dropped file creates its block right before the upload starts. Notion
        // only signs an upload for a block it knows, so wait until the creation is saved
        // (issue #4: "http 400" right after pasting an image).
        if self.creation_unsent(&block) {
            if !self.waiting_uploads.iter().any(|(waiting, _)| *waiting == block) {
                self.waiting_uploads.push((block, path));
            }
            return;
        }
        let (Some(client), Some(events), Some(wake)) = (
            self.sync.client.clone(),
            self.events_tx.clone(),
            self.waker.clone(),
        ) else {
            self.attachment_failed(&block, tx);
            self.error("Upload", "Sign in to upload files", tx);
            return;
        };
        let block_type = self.records.block(&block).map(|b| b.block_type().to_owned());
        let cover = block_type.as_deref() == Some("page");
        let requested_kind = if cover {
            Some("cover".to_owned())
        } else {
            block_type.filter(|kind| matches!(kind.as_str(), "image" | "file" | "pdf" | "video" | "audio"))
        };
        let space = self.edit_context().space_id;
        self.toast(if cover { "Uploading cover…" } else { "Uploading file…" }, tx);
        std::thread::spawn(move || {
            let result = (|| -> Result<_, String> {
                if client.is_read_only() {
                    return Err("Uploads are disabled in read-only mode".into());
                }
                let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                let metadata = file.metadata().map_err(|e| e.to_string())?;
                if !metadata.is_file() {
                    return Err("Only regular files can be uploaded".into());
                }
                if metadata.len() > MAX_UPLOAD {
                    return Err("File exceeds the 512 MB upload limit".into());
                }
                let mut data = Vec::new();
                file.take(MAX_UPLOAD + 1)
                    .read_to_end(&mut data)
                    .map_err(|e| e.to_string())?;
                if data.len() as u64 > MAX_UPLOAD {
                    return Err("File exceeds the 512 MB upload limit".into());
                }
                let size = data.len() as u64;
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let (mime, kind) = file_type(&path);
                let signed = client
                    .get_upload_space_file_url(&name, mime, size, "block", &block, &space)
                    .map_err(|e| upload_error("Notion did not prepare the upload", &e))?;
                let source = signed["url"]
                    .as_str()
                    .filter(|s| s.starts_with("attachment:"))
                    .ok_or("Upload response has no attachment URL")?
                    .to_owned();
                if client.is_read_only() {
                    return Err("Uploads are disabled in read-only mode".into());
                }
                client
                    .upload_file(&signed, &name, mime, data)
                    .map_err(|e| upload_error("The file storage rejected the upload", &e))?;
                Ok((
                    source,
                    requested_kind.unwrap_or_else(|| kind.to_owned()),
                    size,
                ))
            })();
            let _ = events.send(AppEvent::UploadDone {
                client,
                space,
                block,
                result,
            });
            wake();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_errors_name_the_step_and_the_reason() {
        let storage = notion_api::Error::Http { status: 400, body: "<Error><Code>InvalidArgument</Code><Message>POST requires exactly one file upload per request.</Message></Error>".into() };
        assert_eq!(upload_error("The file storage rejected the upload", &storage),
            "The file storage rejected the upload: http 400 (POST requires exactly one file upload per request.)");
        let notion = notion_api::Error::Http { status: 400, body: r#"{"isNotionError":true,"name":"ValidationError","debugMessage":"Invalid input."}"#.into() };
        assert_eq!(upload_error("Notion did not prepare the upload", &notion), "Notion did not prepare the upload: http 400 (Invalid input.)");
        assert_eq!(upload_error("Step", &notion_api::Error::Http { status: 400, body: String::new() }), "Step: http 400");
    }
    #[test]
    fn classifies_attachments() {
        for (name, mime, kind) in [
            ("Photo.PNG", "image/png", "image"),
            ("scan.PDF", "application/pdf", "pdf"),
            ("archive.zip", "application/zip", "file"),
            ("no-extension", "application/octet-stream", "file"),
            ("Clip.MP4", "video/mp4", "video"),
            ("Phone.mov", "video/quicktime", "video"),
            ("Clip.m4v", "video/x-m4v", "video"),
            ("Clip.webm", "video/webm", "video"),
            ("Voice Memo.mp3", "audio/mpeg", "audio"),
            ("Voice Memo.m4a", "audio/mp4", "audio"),
            ("Voice Memo.wav", "audio/wav", "audio"),
            ("Voice Memo.aac", "audio/aac", "audio"),
            ("Voice Memo.ogg", "audio/ogg", "audio"),
            ("Voice Memo.flac", "audio/flac", "audio"),
            ("Quarterly Review.pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation", "file"),
            ("Meeting Notes.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "file"),
            ("Budget 2027.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "file"),
            ("Deck.key", "application/vnd.apple.keynote", "file"),
            ("Letter.pages", "application/vnd.apple.pages", "file"),
            ("Sheet.numbers", "application/vnd.apple.numbers", "file"),
            ("notes.md", "text/plain", "file"),
        ] {
            assert_eq!(file_type(std::path::Path::new(name)), (mime, kind), "{name}");
        }
    }
}
