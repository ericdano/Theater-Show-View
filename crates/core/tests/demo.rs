//! The demo show runs through the real QLab and Eos connections: cue lists
//! load, GOs move the playhead and fire cues, and notes are seeded.

use std::time::Duration;

use cueview_core::{Core, CoreConfig, Request, Role, demo};
use serde_json::Value;

fn count_cues(structure: &Value) -> usize {
    let lists = |v: &Value| v["lists"].as_array().map_or(0, |ls| ls.iter().map(|l| l["cues"].as_array().map_or(0, Vec::len)).sum());
    lists(structure) + structure["workspaces"].as_array().map_or(0, |ws| ws.iter().map(lists).sum())
}

#[tokio::test(flavor = "multi_thread")]
async fn demo_show_loads_and_runs() {
    let core = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![]);
    let _demo = demo::start(&core).await.unwrap();

    let mut loaded = false;
    for _ in 0..200 {
        let d = core.devices.snapshots();
        let cues: Vec<usize> = d.iter().map(|d| count_cues(&d.structure)).collect();
        if d.len() == 2 && d.iter().all(|d| d.status.state == "live") && cues.iter().sum::<usize>() == 15 + 12 {
            loaded = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(loaded, "both demo devices connect and load their cues: {:#?}", core.state()["devices"]);

    let notes = core.handle(Request::GetState, Role::View).await.unwrap()["notes"]["notes"].as_array().unwrap().len();
    assert_eq!(notes, 10);

    // The first GO (3 s in) fires QLab 1 and Eos 1: playheads move to 2.
    let mut moved = false;
    for _ in 0..120 {
        let live: Vec<Value> = core.devices.snapshots().into_iter().map(|d| d.live).collect();
        let s = serde_json::to_string(&live).unwrap();
        if s.contains("demo-q2") && s.contains("\"1/2\"") {
            moved = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(moved, "playheads advance after the first GO: {:#?}", core.devices.snapshots().iter().map(|d| &d.live).collect::<Vec<_>>());
    core.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn restoring_a_backup_puts_each_show_back() {
    // Back up the demo's notes (two shows), then restore them into an empty engine
    // with no devices connected: each note goes back to its own show and cue.
    let src = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![]);
    let demo = demo::start(&src).await.unwrap();
    let backup: Vec<cueview_core::notes::Note> =
        serde_json::from_value(src.state()["notes"]["notes"].clone()).unwrap();
    drop(demo);
    src.shutdown();

    let dst = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![]);
    let r = dst.handle(Request::RestoreNotes { notes: backup.clone(), replace: false }, Role::Edit).await.unwrap();
    assert_eq!(r["shows"], 2);
    assert_eq!(r["summary"]["imported"], 10);
    assert_eq!(r["summary"]["unmatched"].as_array().unwrap().len(), 0);
    let got: Vec<cueview_core::notes::Note> = serde_json::from_value(dst.state()["notes"]["notes"].clone()).unwrap();
    for n in &backup {
        assert!(got.iter().any(|g| g.scope == n.scope && g.cue_id == n.cue_id && g.title == n.title && g.at == n.at));
    }
    // Restoring again adds nothing; replacing swaps them like for like.
    let again = dst.handle(Request::RestoreNotes { notes: backup.clone(), replace: false }, Role::Edit).await.unwrap();
    assert_eq!(again["summary"]["skipped"], 10);
    let replaced = dst.handle(Request::RestoreNotes { notes: backup, replace: true }, Role::Edit).await.unwrap();
    assert_eq!(replaced["summary"]["removed"], 10);
    assert_eq!(dst.state()["notes"]["notes"].as_array().unwrap().len(), 10);
    // A view-only app can't restore.
    assert!(dst.handle(Request::RestoreNotes { notes: vec![], replace: false }, Role::View).await.is_err());
}
