//! End-to-end relay: a server talks to a fake QLab once; two apps connect to the
//! server, one with the view passcode and one with the edit passcode.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cueview_core::client::RemoteClient;
use cueview_core::device::DeviceKind;
use cueview_core::notes::{Note, Trigger};
use cueview_core::server::{self, ServerConfig};
use cueview_core::{Core, CoreConfig, Emit, Request, Role};
use serde_json::Value;
use tokio::net::TcpListener;

mod common;

#[derive(Default)]
struct Log(Mutex<Vec<(String, Value)>>);
impl Emit for Log {
    fn emit(&self, event: &str, payload: Value) {
        self.0.lock().unwrap().push((event.to_string(), payload));
    }
}
impl Log {
    fn has(&self, f: impl Fn(&str, &Value) -> bool) -> bool {
        self.0.lock().unwrap().iter().any(|(e, p)| f(e, p))
    }
}

async fn until(f: impl Fn() -> bool, secs: u64) -> bool {
    for _ in 0..secs * 20 {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn apps_share_one_device_connection_and_notes() {
    // Fake QLab; count how many connections it receives.
    let qlab = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let qlab_port = qlab.local_addr().unwrap().port();
    let qlab_conns = Arc::new(Mutex::new(0));
    let conns = qlab_conns.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = qlab.accept().await {
            *conns.lock().unwrap() += 1;
            tokio::spawn(common::fake_qlab(s, None));
        }
    });

    let core = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![]);
    let srv = server::start(
        core.clone(),
        ServerConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            view_passcode: "crew".into(),
            edit_passcode: "sm".into(),
            name: "Test server".into(),
        },
    )
    .await
    .unwrap();
    let addr = srv.addr.to_string();

    let crew_log = Arc::new(Log::default());
    let sm_log = Arc::new(Log::default());
    let bad_log = Arc::new(Log::default());
    let crew = RemoteClient::start(&addr, "crew", "SL iPad", crew_log.clone());
    let sm = RemoteClient::start(&addr, "sm", "SM laptop", sm_log.clone());
    let bad = RemoteClient::start(&addr, "guess", "?", bad_log.clone());

    assert!(until(|| crew.status().state == "live" && sm.status().state == "live", 5).await);
    assert_eq!(crew.status().role, Some(Role::View));
    assert_eq!(sm.status().role, Some(Role::Edit));
    assert_eq!(crew.status().server, "Test server");
    assert!(until(|| bad.status().state == "rejected", 5).await, "wrong passcode refused");

    // Crew can't edit.
    let err = crew.request(Request::AddDevice { kind: DeviceKind::Qlab, host: "127.0.0.1".into(), port: Some(qlab_port), name: None, group: None }).await;
    assert!(err.unwrap_err().contains("view-only"));

    // SM adds the device; both apps see its cues arrive.
    sm.request(Request::AddDevice { kind: DeviceKind::Qlab, host: "127.0.0.1".into(), port: Some(qlab_port), name: None, group: None })
        .await
        .unwrap();
    let cues = |l: &Log| l.has(|e, p| e == "device-structure" && p["structure"]["workspaces"][0]["lists"][0]["cues"].as_array().map(Vec::len) == Some(2));
    assert!(until(|| cues(&crew_log) && cues(&sm_log), 5).await, "both apps got the cue list");

    // SM writes a note; the crew app receives it.
    let note = Note {
        id: String::new(), scope: "W".into(), scope_name: "Test".into(), cue_id: "a".into(),
        cue_number: "1".into(), cue_name: String::new(), trigger: Trigger::Go,
        title: "Wagon SL".into(), body: "Clear the wagon before cue 2".into(), at: None, updated_at: 0,
    };
    sm.request(Request::SaveNote { note }).await.unwrap();
    assert!(until(|| crew_log.has(|e, p| e == "notes-changed" && p["notes"][0]["title"] == "Wagon SL"), 5).await);

    // The state a newly joined app gets includes the note and the device.
    let state = crew.request(Request::GetState).await.unwrap();
    assert_eq!(state["notes"]["notes"].as_array().unwrap().len(), 1);
    assert_eq!(state["devices"].as_array().unwrap().len(), 1);

    // QLab was connected to exactly once, however many apps are watching.
    assert_eq!(*qlab_conns.lock().unwrap(), 1);

    // The operator sees both apps and disconnects the crew iPad: it is refused
    // from then on, not reconnected; the SM laptop (same address here) stays.
    let apps = srv.sessions();
    assert_eq!(apps.len(), 2);
    let ipad = apps.iter().find(|i| i.name == "SL iPad").unwrap();
    assert_eq!(ipad.role, Role::View);
    assert!(srv.disconnect(ipad.id));
    assert!(until(|| crew.status().state == "rejected", 5).await);
    assert!(crew.status().detail.contains("Disconnected by the server"));
    assert_eq!(sm.status().state, "live");
    assert_eq!(srv.sessions().len(), 1);
    assert_eq!(srv.blocked().len(), 1);
    let again = RemoteClient::start(&addr, "crew", "SL iPad", Arc::new(Log::default()));
    assert!(until(|| again.status().state == "rejected", 5).await, "still refused on reconnect");
    again.stop();
    srv.allow(&srv.blocked()[0]);
    let back = RemoteClient::start(&addr, "crew", "SL iPad", Arc::new(Log::default()));
    assert!(until(|| back.status().state == "live", 5).await, "allowed again");
    back.stop();

    // Stopping the server disconnects apps; they go back to retrying.
    srv.stop();
    assert!(until(|| crew.status().state != "live", 5).await);
    crew.stop();
    sm.stop();
    bad.stop();
    core.shutdown();
}
