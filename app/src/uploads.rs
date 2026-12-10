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
        "txt" | "md" => ("text/plain", "file"),
        "zip" => ("application/zip", "file"),
        _ => ("application/octet-stream", "file"),
    }
}

impl AppState {
    pub(crate) fn attachment_failed(&mut self, block: &str, tx: &mut Tx) {
        if let Ok(action) =
            notion_model::actions::fail_attachment(&self.records, &self.edit_context(), block)
        {
            let _ = self.apply_action(&action, tx);
            self.blocks_changed(&[block.to_owned()]);
        }
    }

    pub(crate) fn upload_attachment(&mut self, block: String, path: PathBuf, tx: &mut Tx) {
        if self.read_only() {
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
        let requested_kind = self
            .records
            .block(&block)
            .map(|b| b.block_type().to_owned())
            .filter(|kind| matches!(kind.as_str(), "image" | "file" | "pdf"));
        let space = self.edit_context().space_id;
        self.toast("Uploading file…", tx);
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
                    .map_err(|e| e.to_string())?;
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
                    .map_err(|e| e.to_string())?;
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
    fn classifies_attachments() {
        for (name, kind) in [
            ("Photo.PNG", "image"),
            ("scan.PDF", "pdf"),
            ("archive.zip", "file"),
            ("no-extension", "file"),
        ] {
            assert_eq!(file_type(std::path::Path::new(name)).1, kind);
        }
    }
}
