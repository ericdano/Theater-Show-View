//! Talk's server runs on the computers that share (Mac, Windows, Linux):
//! never on a phone or tablet, which only connect to one.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::Emit;

pub const DEFAULT_PORT: u16 = 64738;

#[derive(Debug, Clone)]
pub struct TalkConfig {
    pub port: u16,
    pub name: String,
    pub view_passcode: String,
    pub edit_passcode: String,
}

pub struct Intercom;

const NOT_HERE: &str = "talk's server runs on the computer that shares the show";

impl Intercom {
    pub fn new(_: Arc<dyn Emit>, _: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self)
    }
    pub fn start(self: &Arc<Self>, _: TalkConfig) {}
    pub fn stop(&self) {}
    pub fn state(&self) -> Value {
        json!({ "running": false, "port": DEFAULT_PORT, "error": "", "channels": [], "users": [] })
    }
    pub fn channels(&self) -> Vec<(u32, String)> {
        Vec::new()
    }
    pub fn add_channel(&self, _: &str) -> Result<Value, String> {
        Err(NOT_HERE.into())
    }
    pub fn rename_channel(&self, _: u32, _: &str) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    pub fn remove_channel(&self, _: u32) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    pub fn mute_user(&self, _: u32, _: bool) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
    pub fn kick_user(&self, _: u32) -> Result<(), String> {
        Err(NOT_HERE.into())
    }
}
