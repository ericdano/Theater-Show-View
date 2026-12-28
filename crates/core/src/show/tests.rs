use super::*;
use crate::device::DeviceKind;
use crate::{Core, CoreConfig, Request, Role};
use std::collections::HashMap;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tsv-show-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn qlab(id: &str, host: &str, passcode: &str) -> DeviceConfig {
    let mut fields = HashMap::new();
    fields.insert("passcode".to_string(), passcode.to_string());
    fields.insert("a".to_string(), "1".to_string());
    fields.insert("z".to_string(), "2".to_string());
    DeviceConfig { id: id.into(), kind: DeviceKind::Qlab, name: String::new(), host: host.into(), port: 53000, fields, enabled: true, group: String::new() }
}

fn camera(id: &str, password: &str) -> CameraConfig {
    CameraConfig { id: id.into(), name: "Stage".into(), url: "rtsp://10.0.0.9/stage".into(), username: "op".into(), usb: None, audio: String::new(), password: password.into() }
}

fn sample() -> Content {
    Content { devices: vec![qlab("d1", "10.0.0.1", "1234"), qlab("d2", "10.0.0.2", "")], cameras: vec![camera("c1", "secret")], ..Content::default() }
}

#[test]
fn fingerprint_ignores_order_and_follows_changes() {
    let a = sample();
    let mut b = sample();
    b.devices.reverse();
    assert_eq!(a.fingerprint(), b.fingerprint());
    b.devices[0].name = "Sound".into();
    assert_ne!(a.fingerprint(), b.fingerprint());
    assert_ne!(a.fingerprint(), a.clone().without_passwords().fingerprint());
}

#[test]
fn passwords_stay_out_unless_asked_and_are_kept_on_open() {
    let dir = temp("pw");
    let file = dir.join("Show.theatershow");
    write(&file, sample(), false).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("secret") && !text.contains("1234"), "{text}");
    assert!(read(&file).unwrap().content.devices[0].fields.contains_key("a"));

    // This computer has the passwords: opening the file keeps them.
    let data = dir.join("data");
    sample().store(&data).unwrap();
    assert_eq!(open(&data, &file).unwrap(), "Show");
    let now = Content::load(&data);
    assert_eq!(now.cameras[0].password, "secret");
    assert_eq!(now.devices.iter().find(|d| d.id == "d1").unwrap().fields["passcode"], "1234");
    let st = ShowState::load(&data).unwrap();
    assert!(!st.info(&now).modified);
    assert!(!st.passwords);

    // With passwords: they are in the file.
    write(&file, sample(), true).unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains("secret"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rejects_other_files_and_newer_versions() {
    let dir = temp("bad");
    let p = dir.join("x.theatershow");
    std::fs::write(&p, "{\"format\":\"cueview-notes\",\"version\":1}").unwrap();
    assert!(read(&p).unwrap_err().contains("isn't a Theater Show View show"));
    std::fs::write(&p, "not json").unwrap();
    assert!(read(&p).is_err());
    std::fs::write(&p, format!("{{\"format\":\"{FORMAT}\",\"version\":99}}")).unwrap();
    assert!(read(&p).unwrap_err().contains("newer version"));
    let _ = std::fs::remove_dir_all(dir);
}

fn start(dir: &Path) -> Arc<Core> {
    Core::start(CoreConfig { data_dir: Some(dir.to_path_buf()), networks: vec![], discovery: false }, vec![])
}

use std::sync::Arc;

#[tokio::test]
async fn save_change_new_and_open_again() {
    let dir = temp("core");
    let data = dir.join("data");
    let core = start(&data);
    // A folder from before show files: an untitled show, nothing to save yet.
    let info = core.show_info();
    assert_eq!((info.name.as_str(), info.has_file, info.modified), (UNTITLED, false, false));
    assert!(core.handle(Request::SaveShow, Role::Edit).await.unwrap_err().contains("hasn't been saved"));

    core.handle(
        Request::AddCamera { name: "Stage".into(), url: "rtsp://op:pw@10.0.0.9/stage".into(), username: None, password: None, usb: None },
        Role::Edit,
    )
    .await
    .unwrap();
    assert!(core.show_info().modified);

    // Save As adds the extension; then the show is named after its file.
    let info = core.save_show(Some(&dir.join("Midnight")), Some(false)).unwrap();
    assert_eq!((info.name.as_str(), info.file.as_str(), info.modified, info.has_file), ("Midnight", "Midnight.theatershow", false, true));
    let file = dir.join("Midnight.theatershow");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("\"pw\""));

    // A change, then Save (to the same file, as an app on the network would).
    core.handle(Request::SaveBoard { name: "Booth".into(), layout: serde_json::json!({ "panels": [] }) }, Role::Edit).await.unwrap();
    assert!(core.show_info().modified);
    assert!(core.handle(Request::SaveShow, Role::View).await.is_err());
    core.handle(Request::SaveShow, Role::Edit).await.unwrap();
    assert!(!core.show_info().modified);
    assert_eq!(read(&file).unwrap().content.boards.len(), 1);

    // New show, keeping the camera: boards go, the camera (and its password) stays.
    core.shutdown();
    drop(core);
    new(&data, true).unwrap();
    let core = start(&data);
    assert!(core.boards.snapshot().is_empty());
    assert_eq!(core.cameras.configs()[0].password, "pw");
    let info = core.show_info();
    assert_eq!((info.name.as_str(), info.has_file, info.modified), (UNTITLED, false, true));

    // Open the saved show again: the board is back, the password kept from this computer.
    core.shutdown();
    drop(core);
    assert_eq!(open(&data, &file).unwrap(), "Midnight");
    let core = start(&data);
    assert_eq!(core.boards.snapshot().len(), 1);
    assert_eq!(core.cameras.configs()[0].password, "pw");
    let info = core.show_info();
    assert_eq!((info.name.as_str(), info.modified), ("Midnight", false));
    assert_eq!(core.state()["show"]["name"], "Midnight");
    core.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn autosave_keeps_the_file_current() {
    let dir = temp("auto");
    let core = start(&dir.join("data"));
    let file = dir.join("Server show.theatershow");
    core.save_show(Some(&file), Some(false)).unwrap();
    core.set_autosave(true);
    core.handle(Request::SaveBoard { name: "Booth".into(), layout: serde_json::json!({}) }, Role::Edit).await.unwrap();
    assert!(!core.show_info().modified);
    assert_eq!(read(&file).unwrap().content.boards.len(), 1);
    core.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn show_files_carry_the_script_and_its_marks() {
    use crate::script::store::CueMark;
    use crate::script::{Block, BlockKind, Script};
    let dir = temp("script");
    let mut c = Content::default();
    let block = Block { id: 1, kind: BlockKind::Dialogue, speaker: Some("Otto".into()), text: "Sorry.".into(), page: 0, parallel: None, column: 0, number: None };
    c.script = Some(Script { title: "Midnight".into(), source: "x.pdf".into(), blocks: vec![block], tags: Vec::new() });
    c.marks = vec![CueMark { id: "m".into(), block_id: 1, scope: "W".into(), cue_id: "c1".into(), ..CueMark::default() }];
    let file = dir.join("S.theatershow");
    write(&file, c.clone(), false).unwrap();
    let data = dir.join("data");
    open(&data, &file).unwrap();
    let back = Content::load(&data);
    assert_eq!(back.script, c.script);
    assert_eq!(back.marks, c.marks);
    assert_eq!(back.fingerprint(), c.fingerprint());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn show_files_carry_the_talk_channels() {
    let dir = temp("talk");
    let ch = |id: u32, name: &str| TalkChannel { id, name: name.into() };
    let write_here = |chs: Vec<TalkChannel>| save_json(&dir.join("intercom.json"), &SavedTalk { channels: chs }).unwrap();

    // The default channels count as none, so older shows don't look changed.
    write_here(DEFAULT_TALK_CHANNELS.iter().enumerate().map(|(i, n)| ch(i as u32 + 1, n)).collect());
    assert!(Content::load(&dir).talk_channels.is_empty());

    // A show with its own channels brings them.
    let file = dir.join("Chicago.theatershow");
    write(&file, Content { talk_channels: vec![ch(1, "SM"), ch(2, "Spot ops")], ..Content::default() }, false).unwrap();
    open(&dir, &file).unwrap();
    assert_eq!(Content::load(&dir).talk_channels, vec![ch(1, "SM"), ch(2, "Spot ops")]);
    assert!(!current(&dir).info(&Content::load(&dir)).modified);

    // A show without any keeps this computer's, and isn't marked as changed.
    let old = dir.join("Older.theatershow");
    write(&old, Content::default(), false).unwrap();
    open(&dir, &old).unwrap();
    assert_eq!(Content::load(&dir).talk_channels, vec![ch(1, "SM"), ch(2, "Spot ops")]);
    assert!(!current(&dir).info(&Content::load(&dir)).modified);

    // So does a new show.
    new(&dir, false).unwrap();
    assert_eq!(Content::load(&dir).talk_channels.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}
