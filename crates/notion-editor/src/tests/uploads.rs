use super::*;

struct LocalFile(std::path::PathBuf);
impl LocalFile {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rotion-{}-{name}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"test upload").unwrap();
        Self(path)
    }
}
impl Drop for LocalFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn drop_uploads_multiple_files_in_order_and_can_undo() {
    let first = LocalFile::new("photo.png");
    let second = LocalFile::new("report.pdf");
    let mut rt = setup();
    rt.state.editor.drain_effects();
    let at = rt.find("text-block").unwrap();
    rt.drop_files(vec![first.0.clone(), second.0.clone()], Some(at));
    rt.frame(0.03);
    let children: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(children.len(), 3);
    assert_eq!(children[0], "block");
    let effects = rt.state.editor.drain_effects();
    let uploads: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            EditorEffect::UploadImage { block_id, path } => Some((block_id.clone(), path.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        uploads,
        vec![
            (children[1].clone(), first.0.clone()),
            (children[2].clone(), second.0.clone())
        ]
    );
    assert_eq!(
        rt.state.records.block(&children[1]).unwrap().block_type(),
        "embed"
    );
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(!rt.state.records.block(&children[2]).unwrap().alive());
}

#[test]
fn empty_page_accepts_drop_and_read_only_ignores_it() {
    let file = LocalFile::new("file.txt");
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &[]),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let at = rt.find("editor-bottom-space").unwrap();
    rt.drop_files(vec![file.0.clone()], Some(at));
    rt.frame(0.03);
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
    rt.state.env.read_only = true;
    rt.frame(0.04);
    rt.state.editor.drain_effects();
    rt.drop_files(vec![file.0.clone()], Some(at));
    rt.frame(0.05);
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
    assert!(
        !rt.state
            .editor
            .drain_effects()
            .iter()
            .any(|e| matches!(e, EditorEffect::UploadImage { .. }))
    );
}

#[test]
fn upload_completion_preserves_title_and_deleted_block_stays_deleted() {
    let mut s = state();
    let (action, id) = notion_model::actions::create_attachment(
        &s.records,
        &s.env.ctx,
        "page",
        Some("block"),
        "Photo.png",
    )
    .unwrap();
    action.apply(&mut s.records).unwrap();
    let finish = notion_model::actions::finish_attachment(
        &s.records,
        &s.env.ctx,
        &id,
        "attachment:file-id:Photo.png",
        "image",
        123,
    )
    .unwrap();
    assert!(
        finish
            .transaction
            .operations
            .iter()
            .any(|op| op.command == "updateBlockPropertyValue" && op.path == ["properties"])
    );
    assert!(
        !finish
            .transaction
            .operations
            .iter()
            .any(|op| op.command == "update" && op.args.get("properties").is_some())
    );
    finish.apply(&mut s.records).unwrap();
    let block = s.records.block(&id).unwrap();
    assert_eq!(block.block_type(), "image");
    assert_eq!(block.crdt().unwrap().visible_text(), "Photo.png");
    assert_eq!(
        block.properties()["source"][0][0],
        "attachment:file-id:Photo.png"
    );
    assert_eq!(block.value()["file_ids"], json!(["file-id"]));
    s.records.apply_operations(&action.inverse).unwrap();
    assert!(
        notion_model::actions::finish_attachment(
            &s.records,
            &s.env.ctx,
            &id,
            "attachment:file-id:Photo.png",
            "image",
            123
        )
        .is_err()
    );
}

#[test]
fn failed_upload_is_visible_and_invalid_sources_do_not_change_the_block() {
    let mut s = state();
    let (action, id) =
        notion_model::actions::create_attachment(&s.records, &s.env.ctx, "page", None, "file.zip")
            .unwrap();
    action.apply(&mut s.records).unwrap();
    assert!(
        notion_model::actions::finish_attachment(
            &s.records,
            &s.env.ctx,
            &id,
            "https://example.com",
            "file",
            123
        )
        .is_err()
    );
    notion_model::actions::fail_attachment(&s.records, &s.env.ctx, &id)
        .unwrap()
        .apply(&mut s.records)
        .unwrap();
    let block = s.records.block(&id).unwrap();
    assert_eq!(block.block_type(), "embed");
    assert_eq!(block.format()["rotion_upload_status"], "failed");
    assert_eq!(block.crdt().unwrap().visible_text(), "file.zip");
}

#[test]
fn files_copied_from_finder_use_the_upload_path() {
    let file = LocalFile::new("photo.png");
    let mut rt = setup();
    rt.state.editor.drain_effects();
    rt.paste_content(rune::ClipboardContent::new("").with_files([file.0.clone()]));
    rt.frame(0.03);
    assert!(
        rt.state
            .editor
            .drain_effects()
            .iter()
            .any(|e| matches!(e, EditorEffect::UploadImage { path, .. } if path == &file.0))
    );
}

#[test]
fn image_pixels_on_the_clipboard_upload_as_an_image() {
    let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0, 0, 0, 2, 0, 0, 0, 3]].concat();
    let image = rune::ClipboardImage::from_png(png.clone()).unwrap();
    let mut rt = setup();
    rt.state.editor.drain_effects();
    rt.paste_content(rune::ClipboardContent::new("").with_image(image));
    rt.frame(0.03);
    let effects = rt.state.editor.drain_effects();
    let (id, path) = effects
        .iter()
        .find_map(|e| match e {
            EditorEffect::UploadImage { block_id, path } => Some((block_id.clone(), path.clone())),
            _ => None,
        })
        .expect("the pasted image uploads");
    assert_eq!(path.file_name().unwrap(), "image.png");
    assert_eq!(std::fs::read(&path).unwrap(), png);
    assert!(rt.state.records.block(&id).is_some());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn text_beside_a_clipboard_image_pastes_as_text() {
    let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0, 0, 0, 2, 0, 0, 0, 3]].concat();
    let image = rune::ClipboardImage::from_png(png).unwrap();
    let mut rt = setup();
    rt.state.editor.drain_effects();
    rt.paste_content(rune::ClipboardContent::new("cell").with_image(image));
    rt.frame(0.03);
    assert!(!rt.state.editor.drain_effects().iter().any(|e| matches!(e, EditorEffect::UploadImage { .. })));
}

fn slash_media(kind: &str) -> Runtime<State> {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.records_changed(&["block".into()]);
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("/".into()), Mods::default());
    for c in kind.chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert!(rt.find(&format!("slash-item-{kind}")).is_some());
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.records.block("block").unwrap().block_type(), kind);
    assert!(rt.find("attachment-upload-block").is_some());
    rt
}

#[test]
fn image_and_file_slash_commands_create_uploadable_blocks_with_undo() {
    for kind in ["image", "file"] {
        let mut rt = slash_media(kind);
        let at = rt.find("attachment-upload-block").unwrap();
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(0.1);
        let (_, options) = rt.file_dialog().expect("native file picker");
        assert_eq!(options.filters.is_empty(), kind == "file");
        rt.resolve_file_dialog(None).unwrap();
        rt.frame(0.2);
        assert!(
            rt.find("attachment-upload-block").is_some(),
            "cancel preserves the empty block"
        );
        send(
            &mut rt,
            Key::Command('z'),
            Mods {
                cmd: true,
                ..Mods::default()
            },
        );
        assert_eq!(
            rt.state.records.block("block").unwrap().block_type(),
            "text"
        );
        assert_eq!(value(&rt.state, "block"), format!("/{kind}"));
    }
}

#[test]
fn dropping_or_picking_file_fills_the_existing_media_block() {
    for kind in ["image", "file"] {
        for picker in [false, true] {
            let file = LocalFile::new("photo.png");
            let mut rt = slash_media(kind);
            rt.state.editor.drain_effects();
            let at = rt.find("attachment-upload-block").unwrap();
            if picker {
                rt.pointer_down(at.0, at.1);
                rt.pointer_up(at.0, at.1);
                rt.frame(0.1);
                rt.resolve_file_dialog(Some(file.0.clone())).unwrap();
            } else {
                rt.drop_files(vec![file.0.clone()], Some(at));
            }
            rt.frame(0.2);
            let children: Vec<_> = rt
                .state
                .records
                .block("page")
                .unwrap()
                .content_ids()
                .collect();
            assert_eq!(children, ["block"], "fills in place, not a second block");
            assert_eq!(rt.state.records.block("block").unwrap().block_type(), kind);
            assert_eq!(
                rt.state.records.block("block").unwrap().format()["rotion_upload_status"],
                "pending"
            );
            assert!(rt.state.editor.drain_effects().iter().any(|e| matches!(e, EditorEffect::UploadImage { block_id, path } if block_id == "block" && path == &file.0)));
        }
    }
}

#[test]
fn media_slash_with_surrounding_text_preserves_the_paragraph() {
    let mut s = state();
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "text", "Before /image after", &[]),
    );
    let action =
        notion_model::actions::create_media_block(&s.records, &s.env.ctx, "block", 7..13, "image")
            .unwrap();
    action.apply(&mut s.records).unwrap();
    assert_eq!(value(&s, "block"), "Before  after");
    let children: Vec<_> = s.records.block("page").unwrap().content_ids().collect();
    assert_eq!(children.len(), 2);
    assert_eq!(s.records.block(children[1]).unwrap().block_type(), "image");
    s.records.apply_operations(&action.inverse).unwrap();
    assert_eq!(value(&s, "block"), "Before /image after");
}

#[test]
fn image_block_rejects_non_images_and_read_only_hides_picker() {
    let file = LocalFile::new("notes.txt");
    let mut rt = slash_media("image");
    rt.state.editor.drain_effects();
    let at = rt.find("attachment-upload-block").unwrap();
    rt.drop_files(vec![file.0.clone()], Some(at));
    rt.frame(0.1);
    assert!(
        !rt.state
            .editor
            .drain_effects()
            .iter()
            .any(|e| matches!(e, EditorEffect::UploadImage { .. }))
    );
    rt.state.env.read_only = true;
    rt.frame(0.2);
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(0.3);
    assert!(rt.file_dialog().is_none());
}

#[test]
fn enter_after_media_continues_in_a_new_paragraph() {
    for kind in ["image", "file"] {
        let mut rt = slash_media(kind);
        send(&mut rt, Key::Enter, Mods::default());
        send(&mut rt, Key::Text("Continue".into()), Mods::default());
        let ids: Vec<_> = rt
            .state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(rt.state.records.block(ids[0]).unwrap().block_type(), kind);
        assert_eq!(value(&rt.state, ids[1]), "Continue");
    }
}

#[test]
fn uploading_keeps_the_media_frame_and_disables_a_second_picker() {
    for kind in ["image", "file"] {
        let file = LocalFile::new("photo.png");
        let mut rt = slash_media(kind);
        let frame = |rt: &Runtime<State>| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("attachment-upload-block"))
                .unwrap()
        };
        let before = frame(&rt);
        let at = rt.find("attachment-upload-block").unwrap();
        rt.drop_files(vec![file.0.clone()], Some(at));
        rt.frame(0.3);
        let pending = frame(&rt);
        assert_eq!(
            pending.rect, before.rect,
            "upload preserves position and dimensions"
        );
        assert_eq!(pending.radius, before.radius);
        assert_eq!(pending.border_color, before.border_color);
        assert_eq!(pending.role, "progressbar");
        assert!(rt.find("attachment-upload-spinner-block").is_some());
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(0.4);
        assert!(
            rt.file_dialog().is_none(),
            "pending upload must not open another picker"
        );

        rt.update(|s, _| {
            notion_model::actions::fail_attachment(&s.records, &s.env.ctx, "block")
                .unwrap()
                .apply(&mut s.records)
                .unwrap();
            s.editor.records_changed(&["block".into()]);
        });
        rt.frame(0.6);
        let failed = frame(&rt);
        assert_eq!(
            failed.rect, before.rect,
            "failure also keeps the same frame"
        );
        assert!(rt.find("attachment-upload-spinner-block").is_none());
        assert_eq!(failed.role, "button");
    }
}

#[test]
fn video_and_audio_slash_commands_pick_and_validate_their_types() {
    for (kind, good, bad) in [
        ("video", "Clip.mp4", "Voice.mp3"),
        ("audio", "Voice.mp3", "Clip.mp4"),
    ] {
        let mut rt = slash_media(kind);
        let at = rt.find("attachment-upload-block").unwrap();
        rt.state.editor.drain_effects();
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(0.1);
        let (_, options) = rt.file_dialog().expect("native file picker");
        assert!(!options.filters.is_empty(), "{kind} picker filters by type");
        rt.resolve_file_dialog(None).unwrap();
        rt.frame(0.2);
        let wrong = LocalFile::new(bad);
        rt.drop_files(vec![wrong.0.clone()], Some(at));
        rt.frame(0.3);
        assert!(
            !rt.state
                .editor
                .drain_effects()
                .iter()
                .any(|e| matches!(e, EditorEffect::UploadImage { .. })),
            "{kind} block rejects {bad}"
        );
        let right = LocalFile::new(good);
        rt.drop_files(vec![right.0.clone()], Some(at));
        rt.frame(0.4);
        assert_eq!(rt.state.records.block("block").unwrap().block_type(), kind);
        assert!(rt.state.editor.drain_effects().iter().any(
            |e| matches!(e, EditorEffect::UploadImage { block_id, path } if block_id == "block" && path == &right.0)
        ));
    }
}
