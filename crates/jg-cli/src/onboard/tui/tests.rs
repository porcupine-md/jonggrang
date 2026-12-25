use super::*;
use crate::onboard::candi_cfg;
use crate::onboard::checks::{self, fake::Fake};
use crate::onboard::model::{apply, Onboard, Pick, LANES};
use crate::team::Team;
use crate::wizard::{self, Sel, WizardArgs};
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use std::path::{Path, PathBuf};

/// An existing global team file: a lead, two pi workers, a codex reviewer
/// on the code and security lanes, autoscale on.
const TEAM: &str = "\
# my global team
max_agents: 6
tabs:
  - name: team
    layout: main-top
    board: right
agents:
  - name: lead
    role: lead
    harness: claude
    model: opus
    effort: max
    tab: team
  - name: worker-1
    role: worker
    harness: pi
    tab: team
  - name: worker-2
    role: worker
    harness: pi
    tab: team
  - name: reviewer
    role: reviewer
    harness: codex
    tab: team
  - name: reviewer-security
    role: reviewer
    harness: codex
    focus: security
    tab: team
# the board sizes the team
autoscale:
  enabled: true
";

const CANDI: &str = "\
# candi
[theme]
name = \"nord\"
";

const TEAM_PATH: &str = "/home/u/.config/jonggrang/jonggrang.yaml";
const CANDI_PATH: &str = "/home/u/.config/candi/config.toml";

fn report() -> checks::Report {
    let mut f = Fake::with(&["git", "sh", "node", "claude", "pi", "codex", "jonggrang"])
        .ver("git", "git version 2.43.0")
        .ver("node", "v16.0.0")
        .ver("claude", "2.1.3 (Claude Code)")
        .ver("pi", "1.8.0")
        .ver("codex", "codex-cli 0.46.0");
    f.candi = Some(
        "pi: current (v9) (/home/u/.pi/agent/extensions/candi-agent-state.ts)\n\
         claude: outdated (v10 < v11) (/home/u/.claude/hooks/candi-agent-state.sh)\n\
         codex: not installed (/home/u/.codex/candi-agent-state.sh)\n"
            .into(),
    );
    f.exe = Some("/bin/jonggrang".into());
    checks::report(&f, Some(TEAM_PATH.into()))
}

fn loaded(src: &str) -> wizard::Loaded {
    wizard::Loaded {
        src: src.into(),
        team: Team::parse(src).unwrap(),
        exists: true,
        broken: None,
    }
}

fn candi(src: &str, path: &str) -> candi_cfg::Loaded {
    candi_cfg::Loaded {
        path: path.into(),
        src: src.into(),
        exists: true,
        prefs: candi_cfg::read(src).unwrap(),
        broken: None,
    }
}

fn onboard() -> Onboard {
    onboard_with(&WizardArgs::default())
}

fn onboard_with(flags: &WizardArgs) -> Onboard {
    Onboard::new(
        TEAM_PATH.into(),
        loaded(TEAM),
        Some(candi(CANDI, CANDI_PATH)),
        report(),
        flags,
    )
    .unwrap()
}

fn press(o: &mut Onboard, keys: &str) -> Option<Action> {
    let mut last = None;
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\x1b' => KeyCode::Esc,
            '\t' => KeyCode::Tab,
            '<' => KeyCode::Left,
            '>' => KeyCode::Right,
            '^' => KeyCode::Up,
            'v' => KeyCode::Down,
            c => KeyCode::Char(c),
        };
        last = key(o, KeyEvent::new(code, KeyModifiers::NONE));
    }
    last
}

/// ↵ on the selected harness row, ↵ to keep its harness, then Custom…
/// (the presets' last entry): the SPEC text box.
fn custom(o: &mut Onboard) {
    press(o, "\n\n");
    let n = o.picker.as_ref().expect("presets").items.len();
    o.picker.as_mut().unwrap().sel = n - 1;
    press(o, "\n");
}

fn render(o: &Onboard, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| draw(f, o)).unwrap();
    let buf = t.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let mut line = String::new();
        for x in 0..w {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Compare with `src/snapshots/<name>.txt`; `UPDATE_SNAPSHOTS=1` (or a
/// missing file) writes it.
fn snapshot(name: &str, got: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        got, want,
        "snapshot {name} differs (UPDATE_SNAPSHOTS=1 to accept):\n{got}"
    );
}

#[test]
fn onboard_prefills_from_the_existing_config() {
    let o = onboard();
    let v = &o.cur;
    assert_eq!(v, &o.orig, "nothing changed yet");
    assert_eq!(v.lead.spec(), "claude:opus@max");
    assert_eq!(v.worker.spec(), "pi");
    assert_eq!(v.workers, 2);
    assert_eq!(v.reviewer.as_ref().unwrap().spec(), "codex");
    assert_eq!(
        v.lanes.iter().map(String::as_str).collect::<Vec<_>>(),
        ["code", "security"]
    );
    assert!(v.autoscale);
    assert_eq!(v.prefs.theme.as_deref(), Some("nord"));
    assert!(v.prefs.auto_upgrade_on());
    assert!(!o.has_changes());
    assert_eq!(
        o.summary_lines(),
        ["Nothing to change: every step keeps what is there."]
    );
    // Only installed harnesses candi can hook are offered.
    assert_eq!(o.integration_kinds(), ["claude", "pi", "codex"]);
}

#[test]
fn onboard_flags_prefill_on_top_of_the_file() {
    let o = onboard_with(&WizardArgs {
        workers: Some(3),
        lead: Some("pi".into()),
        ..Default::default()
    });
    assert_eq!(o.orig.workers, 2);
    assert_eq!(o.cur.workers, 3);
    assert_eq!(o.cur.lead.spec(), "pi");
    assert_eq!(o.cur.lanes, o.orig.lanes);
    assert!(o.step_changed(Step::Harnesses) && o.step_changed(Step::Team));
    let c = o.changes().unwrap();
    let src = &c.team.unwrap().edit.src;
    assert!(src.contains("name: worker-3"), "{src}");
    assert!(src.starts_with("# my global team\n"), "comments kept");
}

#[test]
fn onboard_next_back_and_skip_keep_values() {
    let mut o = onboard();
    assert_eq!(o.step, Step::Checks);
    press(&mut o, "n");
    assert_eq!(o.step, Step::Harnesses);
    // Space cycles the lead through the harnesses found (claude, pi, codex).
    press(&mut o, " ");
    assert_eq!(o.cur.lead.spec(), "pi");
    assert!(o.step_changed(Step::Harnesses));
    // Skip: the step's edits are undone, and on to Team.
    press(&mut o, "s");
    assert_eq!(o.step, Step::Team);
    assert_eq!(o.cur.lead, o.orig.lead);
    // Workers +, autoscale off, then back and forward keep them.
    press(&mut o, "+");
    assert_eq!(o.cur.workers, 3);
    press(&mut o, "vvvv ");
    assert!(!o.cur.autoscale);
    press(&mut o, "b>");
    assert_eq!(o.step, Step::Team);
    assert_eq!((o.cur.workers, o.cur.autoscale), (3, false));
    // Skip Team: back to what the file has.
    press(&mut o, "s");
    assert_eq!(o.step, Step::Integrations);
    assert_eq!(o.cur, o.orig);
    // b at the start and n at the end stop there.
    for _ in 0..8 {
        press(&mut o, "n");
    }
    assert_eq!(o.step, Step::Summary);
    for _ in 0..8 {
        press(&mut o, "b");
    }
    assert_eq!(o.step, Step::Checks);
}

#[test]
fn onboard_lanes_and_reviewer_stay_consistent() {
    let mut o = onboard();
    press(&mut o, "nn");
    // Team rows: Workers, three lanes, Autoscale, Placement.
    assert_eq!(o.fields().len(), 3 + LANES.len());
    press(&mut o, "v "); // code off
    press(&mut o, "v "); // security off: no lane left, no reviewer
    assert!(o.cur.reviewer.is_none() && o.cur.lanes.is_empty());
    press(&mut o, "v "); // e2e on: a reviewer again, running the lead's harness
    assert_eq!(o.cur.reviewer.as_ref().unwrap().harness, "claude");
    let t = o.new_team();
    let reviewers: Vec<_> = t
        .agents
        .iter()
        .filter(|a| a.role == "reviewer")
        .map(|a| (a.name.as_str(), a.focus.as_deref(), a.harness.as_str()))
        .collect();
    assert_eq!(reviewers, [("reviewer-e2e", Some("e2e"), "claude")]);
    // Adding the security lane back to the file's reviewers.
    let mut o = onboard();
    press(&mut o, "nn");
    press(&mut o, "vvv "); // e2e on
    let t = o.new_team();
    let lanes: Vec<_> = t
        .agents
        .iter()
        .filter(|a| a.role == "reviewer")
        .map(|a| a.focus.as_deref().unwrap_or("code").to_string())
        .collect();
    assert_eq!(lanes, ["code", "security", "e2e"]);
    assert!(t
        .agents
        .iter()
        .all(|a| a.role != "reviewer" || a.harness == "codex"));
}

#[test]
fn onboard_text_edit_validates_specs() {
    let mut o = onboard();
    // ↵ on Lead lists harnesses (claude highlighted); ↵ keeps claude and
    // lists its presets; the last one, Custom…, opens the SPEC box
    // pre-filled with the lead's SPEC.
    press(&mut o, "n");
    custom(&mut o);
    assert!(o.picker.is_none());
    assert_eq!(
        o.editing,
        Some((Field::Lead, "claude:opus@max".to_string()))
    );
    // Clear the pre-filled value, type a bad SPEC: stays editing, says why.
    for _ in 0..20 {
        key(
            &mut o,
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
        );
    }
    press(&mut o, "nosuch\n");
    assert!(o.editing.is_some());
    assert!(
        o.flash.as_deref().unwrap().contains("nosuch"),
        "{:?}",
        o.flash
    );
    for _ in 0..6 {
        key(
            &mut o,
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
        );
    }
    press(&mut o, "codex@high\n");
    assert!(o.editing.is_none() && o.flash.is_none());
    assert_eq!(o.cur.lead.spec(), "codex@high");
    // Esc cancels an edit (Custom… again, type, esc).
    custom(&mut o);
    press(&mut o, "zzz\x1b");
    assert!(o.editing.is_none() && o.picker.is_none());
    assert_eq!(o.cur.lead.spec(), "codex@high");
}

#[test]
fn onboard_enter_on_a_harness_row_opens_a_picker() {
    let mut o = onboard();
    press(&mut o, "n\n");
    let p = o.picker.clone().expect("the harness list");
    assert_eq!(p.field, Field::Lead);
    let kinds: Vec<String> = p.items.iter().map(|i| i.label().0).collect();
    assert_eq!(kinds, ["claude", "pi", "codex"]);
    // The lead's harness is marked and highlighted.
    assert_eq!((p.current, p.sel), (Some(0), 0));
    let out = render(&o, 80, 24);
    assert!(out.contains("Lead: harness"), "{out}");
    assert!(out.contains("● claude"), "{out}");
    assert!(hint(&o).starts_with("↵: use this harness"), "{}", hint(&o));
    // Esc closes it, changing nothing.
    press(&mut o, "\x1b");
    assert!(o.picker.is_none());
    assert_eq!(o.cur.lead.spec(), "claude:opus@max");
    // j to pi, ↵: pi's list starts with the harness default; ↵ takes it.
    press(&mut o, "\nj\n");
    let p = o.picker.clone().expect("pi's presets");
    assert_eq!(p.harness.as_deref(), Some("pi"));
    assert_eq!(p.items[0], Pick::Spec(Sel::kind("pi")));
    assert_eq!(p.items.last(), Some(&Pick::Custom));
    assert_eq!(p.sel, 0);
    press(&mut o, "\n");
    assert!(o.picker.is_none());
    assert_eq!(o.cur.lead.spec(), "pi");
    assert!(render(&o, 80, 24).contains("(was claude:opus@max)"));
    // Back to claude: its list has the default, the team's opus@max, and
    // claude's efforts; no model the team does not use.
    press(&mut o, "\n^\n");
    let p = o.picker.clone().unwrap();
    let specs: Vec<String> = p.items.iter().map(|i| i.label().0).collect();
    assert_eq!(specs[..2], ["claude", "claude:opus@max"]);
    assert!(specs.contains(&"claude@high".to_string()), "{specs:?}");
    assert!(!specs.iter().any(|s| s.contains("sonnet")), "{specs:?}");
    press(&mut o, "j\n");
    assert_eq!(o.cur.lead.spec(), "claude:opus@max");
}

#[test]
fn onboard_reviewer_picker_offers_none_and_marks_missing_harnesses() {
    let mut o = onboard();
    o.go(Step::Harnesses);
    o.focus = None;
    // The workers run pi; on a machine without pi it is still listed.
    o.report
        .harnesses
        .iter_mut()
        .filter(|h| h.kind == "pi")
        .for_each(|h| h.installed = false);
    press(&mut o, "v\n");
    let p = o.picker.clone().unwrap();
    assert_eq!(p.field, Field::Worker);
    assert_eq!(
        p.items.last(),
        Some(&Pick::Harness {
            kind: "pi".into(),
            installed: false
        })
    );
    assert_eq!(p.items[p.sel].label(), ("pi".into(), "(not installed)"));
    assert!(render(&o, 80, 24).contains("pi (not installed)"));
    press(&mut o, "\x1b");
    // The reviewer's list ends with none; picking it drops the lanes.
    press(&mut o, "v\n");
    let p = o.picker.clone().unwrap();
    assert_eq!(p.items.last(), Some(&Pick::NoReviewer));
    press(&mut o, "^^\n");
    assert!(o.picker.is_none());
    assert_eq!(o.cur.reviewer, None);
    assert!(o.cur.lanes.is_empty());
    // And back: none is marked; codex with its default.
    press(&mut o, "\n");
    let p = o.picker.clone().unwrap();
    assert_eq!(p.current, Some(p.items.len() - 1));
    press(&mut o, "^^\n\n");
    assert_eq!(
        o.cur.reviewer.as_ref().map(Sel::spec).as_deref(),
        Some("codex")
    );
    assert!(!o.cur.lanes.is_empty());
}

#[test]
fn onboard_picker_takes_clicks() {
    let mut o = onboard();
    press(&mut o, "n\n");
    let area = Rect::new(0, 0, 80, 24);
    let r = picker_rect(o.picker.as_ref().unwrap(), area);
    // The second entry (pi), then its first preset (the default).
    click(&mut o, area, r.x + 3, r.y + 2);
    assert_eq!(o.picker.as_ref().unwrap().harness.as_deref(), Some("pi"));
    let r = picker_rect(o.picker.as_ref().unwrap(), area);
    click(&mut o, area, r.x + 3, r.y + 1);
    assert!(o.picker.is_none());
    assert_eq!(o.cur.lead.spec(), "pi");
    // A click outside closes it.
    press(&mut o, "\n");
    click(&mut o, area, 0, 0);
    assert!(o.picker.is_none());
}

#[test]
fn onboard_quit_without_changes_or_after_confirming() {
    let mut o = onboard();
    assert_eq!(press(&mut o, "q"), Some(Action::Quit), "nothing to lose");
    let mut o = onboard();
    press(&mut o, "n ");
    assert_eq!(press(&mut o, "q"), None);
    assert!(o.confirm_quit);
    assert_eq!(press(&mut o, "n"), None, "stay");
    assert!(!o.confirm_quit);
    assert_eq!(o.step, Step::Harnesses, "n in the dialog does not move on");
    assert_eq!(press(&mut o, "qy"), Some(Action::Quit));
}

#[test]
fn onboard_quit_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let team = d.path().join("jonggrang.yaml");
    let cfg = d.path().join("config.toml");
    std::fs::write(&team, TEAM).unwrap();
    std::fs::write(&cfg, CANDI).unwrap();
    let mut o = Onboard::new(
        team.clone(),
        loaded(TEAM),
        Some(candi_cfg::load(&cfg).unwrap()),
        report(),
        &WizardArgs::default(),
    )
    .unwrap();
    press(&mut o, "n ");
    press(&mut o, "nn ");
    assert!(o.has_changes());
    assert_eq!(press(&mut o, "qy"), Some(Action::Quit));
    assert_eq!(std::fs::read_to_string(&team).unwrap(), TEAM);
    assert_eq!(std::fs::read_to_string(&cfg).unwrap(), CANDI);
    let names: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

#[test]
fn onboard_summary_diffs_and_write_applies() {
    let d = tempfile::tempdir().unwrap();
    let team = d.path().join("jonggrang.yaml");
    let cfg = d.path().join("candi/config.toml");
    std::fs::write(&team, TEAM).unwrap();
    let mut o = Onboard::new(
        team.clone(),
        loaded(TEAM),
        Some(candi_cfg::load(&cfg).unwrap()),
        report(),
        &WizardArgs::default(),
    )
    .unwrap();
    // Team: 3 workers. Integrations: claude (outdated). Preferences: theme
    // cycled, a machine.
    press(&mut o, "nn+n");
    assert_eq!(o.step, Step::Integrations);
    press(&mut o, " ");
    assert_eq!(o.value(&Field::Integration("claude"), &o.cur), "update");
    press(&mut o, "n ");
    press(&mut o, "vvvvv\nme@box\n");
    assert_eq!(o.cur.machine, "me@box");
    press(&mut o, "n");
    assert_eq!(o.step, Step::Summary);
    let lines = o.summary_lines().join("\n");
    assert!(lines.contains("+- name: worker-3"), "{lines}");
    assert!(
        lines.contains("+[theme]\n+name = \"catppuccin-latte\""),
        "{lines}"
    );
    assert!(lines.contains(
        "run: jonggrang runtime integration install claude  (writes /home/u/.claude/hooks/candi-agent-state.sh)"
    ));
    assert!(lines.contains("run: jonggrang machine add me@box"));
    // w hands the changes over; apply writes them.
    assert_eq!(press(&mut o, "w"), Some(Action::Write));
    let mut ran: Vec<String> = Vec::new();
    let out = apply(&o.changes().unwrap(), &mut |a: &[&str]| {
        ran.push(a.join(" "));
        Ok(0)
    })
    .unwrap();
    assert_eq!(
        ran,
        ["runtime integration install claude", "machine add me@box"]
    );
    assert!(out[0].starts_with("wrote "));
    let written = std::fs::read_to_string(&team).unwrap();
    assert!(written.starts_with("# my global team\n"));
    assert!(written.contains("# the board sizes the team\nautoscale:\n  enabled: true"));
    assert_eq!(
        Team::parse(&written)
            .unwrap()
            .agents
            .iter()
            .filter(|a| a.role == "worker")
            .count(),
        3
    );
    assert_eq!(
        std::fs::read_to_string(&cfg).unwrap().trim(),
        "[theme]\nname = \"catppuccin-latte\""
    );
}

#[test]
fn onboard_checks_copy_and_recheck() {
    let mut o = onboard();
    // Row 0 is git (fine): nothing to copy.
    assert_eq!(press(&mut o, "c"), None);
    // Row 2 is ssh (missing).
    press(&mut o, "vv");
    assert_eq!(
        press(&mut o, "c"),
        Some(Action::Copy(checks::hint("ssh").unwrap().into()))
    );
    // A missing supported harness further down.
    let opencode = 4 + 3;
    o.cursor = opencode;
    assert_eq!(o.selected_hint(), Some("npm i -g opencode-ai"));
    assert_eq!(press(&mut o, "r"), Some(Action::Recheck));
    assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
    assert_eq!(osc52("abc"), "\x1b]52;c;YWJj\x07");
}

#[test]
fn onboard_help_overlay_closes_on_any_key() {
    let mut o = onboard();
    press(&mut o, "?");
    assert!(o.help);
    let out = render(&o, 80, 24);
    assert!(out.contains("keys · any key closes"));
    press(&mut o, "n");
    assert!(!o.help);
    assert_eq!(o.step, Step::Checks, "the closing key does nothing else");
}

/// Every step at 80x24 and 120x40.
#[test]
fn onboard_step_snapshots() {
    let mut o = onboard();
    for s in Step::ALL {
        if s == Step::Summary {
            // A few changes so the Summary has something to show.
            o.cur.workers = 3;
            o.cur.integrations.insert("claude".into());
            o.cur.prefs.prefix = Some("ctrl+a".into());
        }
        o.go(s);
        for (w, h) in [(80, 24), (120, 40)] {
            let out = render(&o, w, h);
            snapshot(&format!("onboard_{}_{w}", s.title().to_lowercase()), &out);
            assert!(out.lines().all(|l| l.chars().count() <= w as usize));
        }
    }
    // Editing and a changed value show in place.
    let mut o = onboard();
    press(&mut o, "n v");
    custom(&mut o);
    assert!(o.editing.is_some());
    snapshot("onboard_harnesses_editing_80", &render(&o, 80, 24));
    // The picker over the step.
    let mut o = onboard();
    press(&mut o, "n\n");
    snapshot("onboard_harnesses_picker_80", &render(&o, 80, 24));
    let _ = PathBuf::new();
}

/// A global file with the lead alone and the default max_agents 6.
const LEAD_ONLY: &str = "\
max_agents: 6
tabs:
  - name: team
    layout: main-top
    board: right
agents:
  - name: lead
    role: lead
    harness: claude
    tab: team
";

fn onboard_file(team: &Path, src: &str) -> Onboard {
    std::fs::write(team, src).unwrap();
    Onboard::new(
        team.to_path_buf(),
        loaded(src),
        None,
        report(),
        &WizardArgs::default(),
    )
    .unwrap()
}

#[test]
fn onboard_raises_max_agents_to_fit_the_team() {
    let d = tempfile::tempdir().unwrap();
    let team = d.path().join("jonggrang.yaml");
    let mut o = onboard_file(&team, LEAD_ONLY);
    press(&mut o, "nn");
    assert_eq!(o.step, Step::Team);
    // The workers count stops at 9: the lead takes the tenth slot.
    assert_eq!(o.workers_cap(), 9);
    press(&mut o, "+++++++++++");
    assert_eq!(o.cur.workers, 9);
    press(&mut o, "\n\x1b");
    o.editing = Some((Field::Workers, "10".into()));
    o.commit();
    assert!(
        o.flash.as_deref().unwrap().contains("at most 9"),
        "{:?}",
        o.flash
    );
    o.editing = None;
    o.flash = None;
    press(&mut o, "nnn");
    assert_eq!(o.step, Step::Summary);
    let lines = o.summary_lines().join("\n");
    assert!(!lines.contains("error:"), "{lines}");
    assert!(
        lines.starts_with("max_agents 6 → 10 (fits the 10 agents chosen)"),
        "{lines}"
    );
    assert!(lines.contains("+max_agents: 10"), "{lines}");
    assert_eq!(press(&mut o, "w"), Some(Action::Write));
    apply(&o.changes().unwrap(), &mut |_: &[&str]| Ok(0)).unwrap();
    let t = Team::parse(&std::fs::read_to_string(&team).unwrap()).unwrap();
    assert_eq!((t.max_agents, t.agents.len()), (10, 10));
}

#[test]
fn onboard_keeps_a_larger_max_agents() {
    let d = tempfile::tempdir().unwrap();
    let team = d.path().join("jonggrang.yaml");
    let src = LEAD_ONLY.replace("max_agents: 6", "max_agents: 8");
    let mut o = onboard_file(&team, &src);
    press(&mut o, "nn+");
    assert_eq!(o.cur.workers, 1);
    assert_eq!(o.max_agents_fit(), None);
    let c = o.changes().unwrap();
    assert_eq!(c.fit, None);
    assert_eq!(c.team.unwrap().team.max_agents, 8);
}

#[test]
fn onboard_a_review_lane_lowers_workers_that_no_longer_fit() {
    let d = tempfile::tempdir().unwrap();
    let mut o = onboard_file(&d.path().join("jonggrang.yaml"), LEAD_ONLY);
    press(&mut o, "nn");
    o.cur.workers = 9;
    // Review lane: code on → lead + reviewer leave room for 8 workers.
    press(&mut o, "v ");
    assert_eq!(o.cur.workers, 8);
    assert!(o.flash.as_deref().unwrap().contains("workers lowered to 8"));
    assert_eq!(o.workers_cap(), 8);
}

#[test]
fn onboard_back_next_buttons_take_tab_enter_and_clicks() {
    let mut o = onboard();
    // Next is focused from the start: ↵ alone walks the quick path.
    assert_eq!(o.focus, Some(Button::Next));
    // The first step's left button is Use defaults, not Back.
    assert_eq!(nav(&o).left_button(), Some(Button::Defaults));
    press(&mut o, "\n");
    assert_eq!(o.step, Step::Harnesses);
    assert_eq!(o.focus, Some(Button::Next));
    // Shift-Tab goes to Back; ↵ presses it.
    o.focus = nav(&o).tab(o.focus, true);
    assert_eq!(o.focus, Some(Button::Back));
    press(&mut o, "\n");
    assert_eq!(o.step, Step::Checks);
    // Back is not on the first step: the focus moves to Next.
    assert_eq!(o.focus, Some(Button::Next));
    // ↓ returns to the rows; Tab comes back to the buttons.
    press(&mut o, "v");
    assert_eq!(o.focus, None);
    press(&mut o, "\t");
    assert_eq!(o.focus, Some(Button::Defaults));
    // Clicks on the buttons row (row 22 of 24).
    let area = Rect::new(0, 0, 80, 24);
    assert_eq!(click(&mut o, area, 75, 22), None);
    assert_eq!(o.step, Step::Harnesses);
    assert_eq!(click(&mut o, area, 4, 22), None);
    assert_eq!(o.step, Step::Checks);
    assert_eq!(click(&mut o, area, 40, 22), None);
    assert_eq!(o.step, Step::Checks);
    // On the Summary, Next is Apply: it hands the changes over (as w).
    o.go(Step::Summary);
    assert_eq!(nav(&o).next, "Apply");
    assert_eq!(click(&mut o, area, 75, 22), Some(Action::Write));
    let shown = render(&o, 80, 24);
    assert!(
        shown.contains("[ ‹ Back ]") && shown.contains("[ Apply ]"),
        "{shown}"
    );
}

#[test]
fn onboard_quick_path_enter_through_every_step_then_apply() {
    let mut o = onboard();
    let shown = render(&o, 100, 30);
    assert!(shown.contains("Step 1 of 6 · Checks"), "{shown}");
    assert!(shown.contains("New here? Press ↵ on Next"), "{shown}");
    assert!(shown.contains("[ Use defaults ]"), "{shown}");
    for _ in 0..5 {
        assert_eq!(press(&mut o, "\n"), None);
    }
    assert_eq!(o.step, Step::Summary);
    assert_eq!(press(&mut o, "\n"), Some(Action::Write));
}

#[test]
fn onboard_use_defaults_jumps_to_the_summary() {
    let mut o = onboard();
    o.focus = Some(Button::Defaults);
    assert_eq!(press(&mut o, "\n"), None);
    assert_eq!(o.step, Step::Summary);
    // On the Summary the focus is on Apply.
    assert_eq!(o.focus, Some(Button::Next));
    let shown = render(&o, 100, 30);
    assert!(shown.contains("Step 6 of 6 · Summary"), "{shown}");
    assert!(
        shown.contains("Nothing is written until you press Apply"),
        "{shown}"
    );
}

#[test]
fn onboard_summary_says_what_apply_writes() {
    let mut o = onboard();
    o.cur.workers = 3;
    o.go(Step::Summary);
    let intro = intro(&o).join("\n");
    assert!(
        intro.contains(&format!("Apply writes: {TEAM_PATH}")),
        "{intro}"
    );
    let mut same = onboard();
    same.go(Step::Summary);
    assert!(intro_has(
        &same,
        "Nothing to change: Apply closes without writing."
    ));
}

fn intro_has(o: &Onboard, s: &str) -> bool {
    intro(o).iter().any(|l| l.contains(s))
}

#[test]
fn onboard_row_hints_say_what_space_and_enter_do() {
    let mut o = onboard();
    o.focus = None;
    o.go(Step::Harnesses);
    o.focus = None;
    let h = hint(&o);
    assert!(
        h.starts_with("↵: choose from list · space: next (claude → "),
        "{h}"
    );
    o.go(Step::Team);
    o.focus = None;
    assert!(hint(&o).starts_with("space or +: one more"), "{}", hint(&o));
    press(&mut o, "v");
    assert_eq!(hint(&o), "space: turn the code review lane off");
    o.focus = Some(Button::Next);
    assert!(
        hint(&o).starts_with("↵: next step (Integrations)"),
        "{}",
        hint(&o)
    );
    // While typing, the hint says how to finish.
    o.focus = None;
    o.go(Step::Harnesses);
    o.focus = None;
    custom(&mut o);
    assert!(hint(&o).starts_with("Type a SPEC"), "{}", hint(&o));
}

#[test]
fn onboard_summary_error_offers_the_step_to_fix() {
    let d = tempfile::tempdir().unwrap();
    let mut o = onboard_file(&d.path().join("jonggrang.yaml"), LEAD_ONLY);
    // Past the cap (set directly; the Team keys never allow it): the lead,
    // 9 workers and 3 reviewers do not fit under max_agents 10.
    o.cur.workers = 9;
    o.cur.reviewer = Some(o.cur.lead.clone());
    o.cur.lanes = LANES.iter().map(|l| l.to_string()).collect();
    o.go(Step::Summary);
    assert_eq!(o.error_step(), Some(Step::Team));
    let lines = o.summary_lines().join("\n");
    assert!(lines.starts_with("error: Team: "), "{lines}");
    assert!(
        lines.contains("Fix it on the Team step: press ‹ Go to Team below"),
        "{lines}"
    );
    assert!(!lines.contains("b goes back to fix it"), "{lines}");
    assert_eq!(nav(&o).left.unwrap().1, "‹ Go to Team");
    assert!(render(&o, 100, 30).contains("[ ‹ Go to Team ]"));
    assert!(intro_has(&o, "Fix the error below first"));
    // Apply refuses; the left button goes straight to Team.
    assert_eq!(press(&mut o, "\n"), None);
    assert!(o.flash.as_deref().unwrap().starts_with("cannot apply"));
    o.focus = Some(Button::Back);
    assert!(hint(&o).contains("go to the Team step"), "{}", hint(&o));
    press(&mut o, "\n");
    assert_eq!(o.step, Step::Team);
}
