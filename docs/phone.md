# Using jonggrang from a phone

![A tour at 46x30, a phone held upright: the team tab, the switcher (ctrl+b w), the board, the pane menu (ctrl+b m) and the file viewer](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/portrait-tour.gif)

A team runs on a computer (your desktop, a server, a cloud machine). From a
phone you SSH into that machine and attach to the team's candi session. The
team keeps working when you lock the phone or lose the connection.

## Connect

1. Install an SSH terminal app on the phone. Any app that does SSH, keeps
   a session alive in the background and has a `ctrl` key on its extra key
   row works.
2. Make the machine reachable. On the same Wi-Fi, its local address is
   enough. From anywhere else, put the phone and the machine on one private
   network (a mesh VPN), or expose SSH on a port you control. Use SSH keys,
   not passwords: most phone SSH apps can create a key and show the public
   half for `~/.ssh/authorized_keys`.
3. SSH in, go to the project and attach:

```bash
cd ~/my-project
jonggrang attach           # the session of this project (a picker when there are several)
jonggrang compact on       # once per team: hide workers and reviewers, the board gets a tab
```

`jonggrang compact on` is the setting that matters on a phone. It hides the
worker and reviewer panes (they keep running) and moves the board to its own
`board` tab, so each tab shows one pane. Run it once, from any terminal of
the machine (for example a new tab, `ctrl+b c`). It stays on until
`jonggrang compact off`. `jonggrang compact status` shows it.

Mobile connections drop. When the app reconnects, run `jonggrang attach`
again: nothing was lost. To keep the SSH session itself across drops, use
an app with a persistent connection mode, or run attach inside a terminal
multiplexer on the machine.

From a laptop, `jonggrang attach --remote` does the SSH step for you:
[Remote teams](remote.md). A phone has no jonggrang binary, so there you SSH
in and run `jonggrang attach` on the machine itself.

No open SSH port on the machine? The [tunnel](tunnel.md) carries ssh
without one, but its client is jonggrang (`tunnel connect --ssh` as an ssh
`ProxyCommand`), which a phone app cannot run. From a phone, reach the
machine through a mesh VPN or a jump host that runs `tunnel join`.

A phone app can also talk to jonggrang directly. The Rust SDK builds for
Android and iOS with its `mobile` feature, which carries the iroh transport
([Mobile: Android and iOS](sdk.md#mobile-android-and-ios)); the TypeScript,
Python and C SDKs use the lite transport. `jonggrang tunnel pair` shows a
QR code that such an app scans to pair, instead of typing the ticket and
code ([Pairing in practice](tunnel.md#pairing-in-practice),
[Pairing from a QR code](sdk.md#pairing-from-a-qr-code)). The app then
drives the teams through the [operator API](operator-mcp.md) in the mode
the host gave it: the board, tasks, messages, reviews. It is not a
terminal: for the candi workspace itself, use SSH as above.

## What to expect

**Held upright (narrower than 65 columns, about 40 to 55 on most phones).**
candi switches to its single-column layout: a two-line header with the
current tab (`tab board · 2/3`) and a `switch` button, then one pane. There
is no sidebar, so `ctrl+b b` does nothing. candi does not turn compact mode
on by itself at this size: run `jonggrang compact on`.

| Board | Pane menu | Switcher |
|---|---|---|
| ![The board at 46x30: tasks with id, title and assignee, the selected task's paths and gate, agents, link and recent events, the key hints wrapped over four lines](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/portrait-board.png) | ![The pane menu (ctrl+b m) at 46x30, every item on screen](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/portrait-menu.png) | ![The switcher (ctrl+b w) at 46x30: agents, spaces, tabs and detach](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/portrait-switcher.png) |

- The board drops what does not fit: long task ids and titles end in `…`,
  the agents' harness column goes, the counts in the header get short
  labels. The key hints wrap instead of running off the edge. `?` opens the
  help over the whole pane.
- The file viewer shows one column at a time. Its header keeps the active
  tab's name and shows only the number for the others (`1 Files  2  3  4  5`).

![The file viewer at 46x30: the header tabs as numbers, a file preview, the key hints](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/portrait-files.png)

**Turned sideways (about 100x24).** The normal layout with the tab bar and
the status line. Below 140x35 candi turns compact mode on by itself (a
toast says so) and collapses the sidebar; `ctrl+b b` shows it again.

| Board | File viewer | Pane menu |
|---|---|---|
| ![The board at 100x24: every column, the dependency of the queued task](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/landscape-board.png) | ![The file viewer at 100x24: the file tree beside a preview](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/landscape-files.png) | ![The pane menu at 100x24](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/phone/landscape-menu.png) |

## The keys that matter

A phone keyboard has `ctrl` and `Esc` on the app's extra key row. These are
enough to drive a team:

| Keys | What |
|---|---|
| `ctrl+b` then `1`…`9` | go to a tab: `team` (the lead), `board`, `files` … |
| `ctrl+b w` | the switcher: agents, tabs and **detach**, to tap |
| `ctrl+b m` | the pane menu: Show board, Hidden agents ▸ (bring a worker back), Add worker, Move to tab ▸ |
| `ctrl+b q` | detach; the team keeps running |
| `j` / `k`, `Enter` | on the board: select a task, jump to its worker's pane |
| `?` | help on the board and in the viewer |
| `q` | quit the board or the viewer (`Esc` does not: a stray `Esc` from the extra key row leaves the board running) |

Typing to the lead works like on a computer: go to the `team` tab and type.
Long prompts are easier with the phone's dictation or a paste.

Every key: [Keybindings](keybindings.md). Compact mode in detail:
[Teams](teams.md).

## Tested sizes

The end-to-end scenario `e2e/33-phone-compact.yaml` attaches at 46x30 with
compact mode on, in a private terminal, and checks that the board and the
pane menu fit, that `Esc` leaves the board running and that `ctrl+b q`
detaches ([End-to-end tests](e2e.md)). The pictures on this page were taken
the same way at 46x30 and 100x24.
