//! Durable link bus on `.jonggrang/state.db`. See ARCHITECTURE.md "Link bus".
use jg_proto::*;
use std::path::Path;

pub struct SqliteInbox {}

impl SqliteInbox {
    /// Open `<root>/.jonggrang/state.db` (creating it and the `messages` table).
    pub fn open(root: &Path) -> Result<Self> {
        let _ = root;
        todo!("jg-link")
    }
}

impl Inbox for SqliteInbox {
    fn send(&self, _f: &str, _t: &str, _b: &str) -> Result<Message> {
        todo!()
    }
    fn unread(&self, _t: &str) -> Result<Vec<Message>> {
        todo!()
    }
    fn ack(&self, _ids: &[i64]) -> Result<()> {
        todo!()
    }
    fn history(&self, _a: &str, _l: usize) -> Result<Vec<Message>> {
        todo!()
    }
}
