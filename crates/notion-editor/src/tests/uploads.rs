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
