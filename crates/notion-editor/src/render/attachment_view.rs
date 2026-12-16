//! Empty image/file blocks offer a file picker and accept drops in place.
use super::*;
use notion_ui::icons;

pub(super) fn placeholder<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
) -> El {
    let image = r.kind == "image";
    let video = r.kind == "video";
    let audio = r.kind == "audio";
    let pending = r.upload_status.as_deref() == Some("pending");
    let label = if pending {
        let name = r
            .segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<String>();
        if name.is_empty() {
            "Uploading…".to_owned()
        } else {
            format!("Uploading {name}…")
        }
    } else if r.upload_status.as_deref() == Some("failed") {
        if r.kind == "embed" {
            "Upload failed — drop the file again to retry".to_owned()
        } else {
            "Upload failed — click to try again".to_owned()
        }
    } else if image {
        "Add an image".to_owned()
    } else if video {
        "Add a video".to_owned()
    } else if audio {
        "Add an audio".to_owned()
    } else {
        "Add a file".to_owned()
    };
    let mut area = row()
        .key(format!("attachment-upload-{}", r.id))
        .w_full()
        .h(42.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(5.0)
        .fill(p.hover)
        .child(icons::ic(
            match r.kind.as_str() {
                "image" => &icons::IMAGE,
                "video" => &icons::FILE_VIDEO,
                "audio" => &icons::FILE_AUDIO,
                _ => &icons::FILE,
            },
            18.0,
            p.text_muted,
        ))
        .child(
            text(label.clone())
                .font(T::BODY)
                .color(p.text_muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if pending {
        area = area.role("progressbar").label(label.clone()).child(
            super::file_view::spinner(16.0, p.text_muted)
                .key(format!("attachment-upload-spinner-{}", r.id))
                .label("Uploading"),
        );
    }
    if !read_only && !pending && r.kind != "embed" {
        let id = r.id.clone();
        area = area
            .role("button")
            .label(label)
            .help("Choose a file or drop it here")
            .hover_fill(p.active)
            .cursor(rune::Cursor::Pointer)
            .on_drop_files(move |s: &mut S, files, tx| lens(s).attach_files(&id, files, tx));
        let id = r.id.clone();
        area = area.on_press_tx(move |s: &mut S, tx| {
            if lens(s).env.read_only {
                return;
            }
            let page = lens(s).editor.page_id.clone();
            let options = rune::FileDialogOptions {
                title: if image {
                    "Choose an image"
                } else if video {
                    "Choose a video"
                } else if audio {
                    "Choose an audio file"
                } else {
                    "Choose a file"
                }
                .into(),
                ..Default::default()
            };
            let options = if image {
                options.filter("Images", super::file_view::IMAGE_EXTENSIONS)
            } else if video {
                options.filter("Videos", super::file_view::VIDEO_EXTENSIONS)
            } else if audio {
                options.filter("Audio", super::file_view::AUDIO_EXTENSIONS)
            } else {
                options
            };
            let id = id.clone();
            tx.open_file(options, move |s: &mut S, answer, tx| {
                let state = lens(s);
                if state.editor.page_id != page || state.env.read_only {
                    return;
                }
                match answer {
                    Ok(Some(path)) => state.attach_files(&id, &[path], tx),
                    Ok(None) => {}
                    Err(e) => state
                        .editor
                        .effects
                        .push(EditorEffect::Toast(e.to_string())),
                }
                tx.instant();
            });
        });
    }
    area
}
