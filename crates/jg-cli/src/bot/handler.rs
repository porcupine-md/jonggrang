//! The bot's behaviours. Each one is a [`Handler`] in [`registry`]: the
//! poll loop (`super::poll_once`) gives every trusted command to the first
//! handler whose [`Handler::handles`] says yes, and calls every handler's
//! [`Handler::tick`] once a poll for work that runs on its own (watching a
//! team, posting a late reply).
//!
//! To add a behaviour: write `bot/<name>.rs` with a type that implements
//! [`Handler`], and put it in [`registry`] in place of its [`Stub`].
use super::command::Command;
use super::{Config, State};
use crate::forge::{Event, Forge, Kind};
use std::path::Path;

/// What a handler works with.
// Fields the stubs leave unread; bot-pickup, bot-review and bot-relay use them.
#[allow(dead_code)]
pub struct Ctx<'a> {
    /// The project root (the shared checkout: never edit it from a handler).
    pub root: &'a Path,
    /// The forge, run with the bot's own login.
    pub forge: &'a dyn Forge,
    pub kind: Kind,
    pub config: &'a Config,
    /// Saved after every event and tick. Keep handler data under
    /// `state.work[<handler name>]`.
    pub state: &'a mut State,
}

impl Ctx<'_> {
    /// Comment on the event's issue or pull/merge request.
    pub fn reply(&self, ev: &Event, body: &str) -> anyhow::Result<()> {
        self.forge.reply(self.root, ev.number, ev.pr, body)
    }
}

/// One behaviour of the bot.
pub trait Handler {
    /// `pickup`, `review`, `relay`: its key in `State::work` and in logs.
    fn name(&self) -> &'static str;
    /// Does this handler take `cmd`?
    fn handles(&self, cmd: &Command) -> bool;
    /// Act on a command from a maintainer (trust is already checked, and
    /// the command's `bot:` switch is on).
    fn handle(&self, ctx: &mut Ctx, ev: &Event, cmd: &Command) -> anyhow::Result<()>;
    /// Work of its own, once a poll. Default: none.
    fn tick(&self, _ctx: &mut Ctx) -> anyhow::Result<()> {
        Ok(())
    }
    /// Lines for `jonggrang bot status`. Default: its `State::work` entry.
    fn status(&self, state: &State) -> Vec<String> {
        state
            .work
            .get(self.name())
            .map(|v| vec![format!("{}: {v}", self.name())])
            .unwrap_or_default()
    }
}

/// Every behaviour, in dispatch order.
pub fn registry() -> Vec<Box<dyn Handler>> {
    vec![
        // bot-pickup: bot/pickup.rs
        Box::new(Stub {
            name: "pickup",
            takes: |c| matches!(c, Command::Pickup | Command::Stop),
        }),
        // bot-review: bot/review.rs
        Box::new(Stub {
            name: "review",
            takes: |c| matches!(c, Command::Review(_)),
        }),
        // bot-relay: bot/relay.rs
        Box::new(Stub {
            name: "relay",
            takes: |c| matches!(c, Command::Ask(_)),
        }),
    ]
}

/// A behaviour that is not built yet: it says so.
pub struct Stub {
    pub name: &'static str,
    pub takes: fn(&Command) -> bool,
}

impl Handler for Stub {
    fn name(&self) -> &'static str {
        self.name
    }

    fn handles(&self, cmd: &Command) -> bool {
        (self.takes)(cmd)
    }

    fn handle(&self, ctx: &mut Ctx, ev: &Event, cmd: &Command) -> anyhow::Result<()> {
        ctx.reply(
            ev,
            &format!(
                "@{} `{}` is not built yet: this bot cannot act on it.",
                ev.author,
                cmd.name()
            ),
        )
    }
}
