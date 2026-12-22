//! MCP server over stdio (JSON-RPC 2.0, newline-delimited). See ARCHITECTURE.md.
use jg_proto::*;
use std::io::{BufRead, Write};

/// Optional live delivery: when a message is sent to an idle agent, prompt it.
pub type Deliver<'a> = &'a dyn Fn(&str, &str) -> Result<()>;

/// Serve until EOF on `input`.
pub fn serve(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
) -> Result<()> {
    let _ = (input, output, id, ledger, inbox, deliver);
    todo!("jg-mcp")
}
