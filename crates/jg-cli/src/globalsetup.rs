//! The flag-driven side of `jonggrang onboard` / `setup`: create or edit
//! the global team config (`$XDG_CONFIG_HOME/jonggrang/jonggrang.yaml`, see
//! [`team::global_path`]) with the team wizard ([`crate::wizard`], shared
//! with `init` and `team set`).
//!
//! `onboard` calls it without a terminal or with `--yes` / `--print` /
//! `--json` (on a terminal it runs its own full-screen wizard,
//! [`crate::onboard`]). Driven by flags, written only with `--yes`. Only
//! that file (and, when comments are lost, its `.bak`) is ever written.
use crate::task::print_json;
#[cfg(doc)]
use crate::team;
use crate::wizard::{self, Target, WizardArgs};
use serde_json::json;
use std::io::IsTerminal;

pub fn run(a: WizardArgs, json: bool) -> anyhow::Result<i32> {
    let target = Target::global()?;
    let path = target.path().to_path_buf();
    let l = wizard::load(&target)?;
    let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if tty && !a.yes && !a.print && !json {
        let stdin = std::io::stdin();
        let mut inp = stdin.lock();
        let mut out = std::io::stderr();
        if let Some(p) = wizard::interactive(&mut inp, &mut out, &path, &l, &a)? {
            wizard::write_and_tell(&p, false)?;
        }
        return Ok(0);
    }
    let p = wizard::from_flags(&path, &l, &a)?;
    let write = a.yes && !a.print && p.changed();
    let bak = if write { p.write()? } else { None };
    if json {
        print_json(&json!({
            "path": path,
            "written": write,
            "changed": p.changed(),
            "backup": bak,
            "diff": p.diff(),
            "team": p.team,
        }));
    } else if write {
        println!("wrote {}", path.display());
        if let Some(b) = bak {
            println!(
                "  comments inside {} were not kept; the old file is {}",
                p.edit.keys.join(", "),
                b.display()
            );
        }
    } else if a.yes && !a.print {
        println!("{} unchanged", path.display());
    } else {
        print!("{}", p.edit.src);
        if !a.print {
            eprintln!(
                "(not written: no terminal; pass --yes to write {})",
                path.display()
            );
        }
    }
    Ok(0)
}
