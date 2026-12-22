//! herdr socket client. See ARCHITECTURE.md and `herdr api schema`.
use jg_proto::*;
use std::path::PathBuf;

pub struct Herdr {
    pub socket: PathBuf,
}

impl Herdr {
    /// Resolve the socket: HERDR_SOCKET_PATH, else HERDR_SESSION
    /// (~/.config/herdr/sessions/<name>/herdr.sock), else ~/.config/herdr/herdr.sock.
    pub fn connect() -> Result<Self> {
        todo!("jg-runtime")
    }
    /// Raw request: returns `result` or maps `error` to Error::Other.
    pub fn call(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
        let _ = (method, params);
        todo!("jg-runtime")
    }
}

impl Runtime for Herdr {
    fn create_workspace(&self, _l: &str, _p: &PaneSpec) -> Result<(String, String)> {
        todo!()
    }
    fn split(&self, _t: &str, _d: &str, _p: &PaneSpec) -> Result<String> {
        todo!()
    }
    fn start_agent(&self, _p: &str, _n: &str, _k: &str, _a: &[String]) -> Result<()> {
        todo!()
    }
    fn prompt(&self, _t: &str, _x: &str) -> Result<()> {
        todo!()
    }
    fn agent_status(&self, _t: &str) -> Result<String> {
        todo!()
    }
    fn wait(&self, _t: &str, _u: &[&str], _ms: u64) -> Result<String> {
        todo!()
    }
    fn read(&self, _t: &str, _l: usize) -> Result<String> {
        todo!()
    }
    fn notify(&self, _t: &str, _b: &str) -> Result<()> {
        todo!()
    }
}
