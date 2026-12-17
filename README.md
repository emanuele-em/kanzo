<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/kanzo-dark.jpg">
    <img alt="kanzo: a tiny kanban board for you and your coding agents" src="docs/img/kanzo-light.jpg">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/emanuele-em/kanzo/actions/workflows/ci.yml"><img src="https://github.com/emanuele-em/kanzo/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/kanzo"><img src="https://img.shields.io/crates/v/kanzo" alt="crates.io"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
</p>

<p align="center">
  English | <a href="README.zh.md">简体中文</a> | <a href="README.tr.md">Türkçe</a> | <a href="README.ja.md">日本語</a>
</p>

Kanzo is a kanban board in your browser and an MCP server in one 5.0 MB program, so you and your coding agents work on the same tasks: on one computer, or on one board shared by all of them. No account, no server, no setup: run `kanzo` and it works.

You never edit a file. Everything is done in one of three places:

- **the board**, in your browser, for you;
- **MCP**, for your agents: they take tasks, move cards and comment;
- **the `kanzo` command**, for the terminal and scripts.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/board-dark.gif">
  <img alt="The Kanzo board: agents move cards while you watch, ⌘K finds a task in any project, a task is made to wait on another, two selected tasks are dragged together, a list groups the tasks by status, the sidebar folds, Laptop A shares the board and Laptop B joins it, with the shared projects in its sidebar under its own" src="docs/img/board-light.gif">
</picture>

## Install

> [!TIP]
> **Just ask your agent:** *"install Kanzo from github.com/emanuele-em/kanzo."*

```sh
curl -LsSf https://github.com/emanuele-em/kanzo/releases/latest/download/kanzo-installer.sh | sh
```

For macOS and Linux, including every Raspberry Pi. On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/emanuele-em/kanzo/releases/latest/download/kanzo-installer.ps1 | iex"
```

Both add Kanzo to your `PATH`, for terminals you open from then on. To use it in the one you installed from, run `source $HOME/.cargo/env` (`env.fish` in fish), or open a new one.

Or download the Windows zip from the [latest release](https://github.com/emanuele-em/kanzo/releases/latest) and put `kanzo.exe` in a folder named `bin` on your `PATH`, like `%USERPROFILE%\.cargo\bin`: the board updates itself only there.

On macOS and Linux, Homebrew installs it too, and `brew upgrade kanzo` updates it:

```sh
brew install kanzo
```

Every release is signed by GitHub: check a download with `gh attestation verify <file> --repo emanuele-em/kanzo`. Or with Cargo:

```sh
cargo install kanzo
```

## Start

> [!TIP]
> **Just ask your agent:** *"start Kanzo and keep it running at login."*

```sh
kanzo
```

The board opens at http://localhost:4242. That's all the setup there is: the first run creates `~/kanzo`, and the whole board lives in it.

| Key | Does |
| --- | --- |
| `n` | New task |
| `/` or `⌘K` | Search every project |
| `f` | Filter the board; `↵` keeps the filter |
| `Tab` | Move to the description |
| `⌘↵` | Save and close |
| `Esc` | Keep what you typed in a description or tags; cancel other fields |

## Use the board

> [!TIP]
> **Just ask your agent:** *"mark kanzo#12 as human, and set its URL to github.com/acme/api/pull/482."*

- **From the terminal:** `kanzo add "Fix the login redirect"` adds a task to the project of the folder's git repo, as an agent would, on the shared board too if this computer joined one. `-p api` picks the project.
- **Select tasks:** `⌘`-click them, or drag on empty board space, then move, tag or delete them together. Drag one and the rest follow.
- **List view:** the list icon shows the same tasks as rows to sort and group.
- **Human tasks:** mark a task Human and agents leave it to you. The person icon shows only those.
- **Priority:** give a task P0, the highest, to P3. Agents take higher ones first, and a task without one counts as P2, so a board without priorities works as before. The list sorts and groups by it. Agents set it with `priority`. Turn Priority off in Settings and agents go by the column again.
- **Images:** paste or drop one into a task or a comment.
- **Move to another project:** pick it in a task's panel. Its number stays, so `api#12` becomes `web#12`. Agents move it with `project`.
- **Links:** give a task a URL, like its pull request, and open it from its card. Agents set it with `url`.
- **Files:** `[name](file:///path)` in a description or comment opens in your editor.
- **Task panel:** drag its left edge to resize it, or expand it to the whole window. Double-click the edge to reset it.
- **Sidebar:** the panel button beside search folds it to its icons. Drag a project to reorder the list, for everyone on a shared board. A project with no open tasks can be archived from its **⋯** menu: it moves to a folded **Archived** group under the others and keeps its tasks, and agents' `list_projects` leaves it out until it has an open task again. **Restore** brings it back.
- **App:** in Chrome or Edge, **Install app** at the bottom of the sidebar makes the board an app of its own. `⌘1`–`⌘8` pick a project, `⌘9` the last one, `⌘0` all of them. On macOS, `kanzo` then opens it instead of a tab, on the default port.
- **Updates:** when a new version is out, the sidebar offers it. One click installs it.

## Connect your agents

> [!TIP]
> **Just ask your agent:** *"add Kanzo as your MCP server,"* then restart it.

```sh
kanzo connect
```

It adds Kanzo to Claude Code, Codex and Gemini CLI, whichever are installed, each through its own command. Run it again any time: an agent that already has Kanzo is left alone. Or add it by hand:

```sh
claude mcp add kanzo --scope user -- kanzo mcp   # Claude Code
codex mcp add kanzo -- kanzo mcp                 # Codex
gemini mcp add --scope user kanzo kanzo mcp      # Gemini CLI
```

Other MCP clients: run `kanzo mcp` (apps like Raycast need the full path, from `which kanzo`), or use the running board at `http://localhost:4242/mcp`.

Then ask: *"take the next task from kanzo and do it."* The agent:

- finds the project from the git remote of its repo, on GitHub, GitLab or another host; link more repos from the project's ⋯ menu;
- moves the card to `doing` and comments as it works;
- attaches a screenshot it took by its path, with `images` on `create_task`, `update_task` or `add_comment`: Kanzo copies it into its own storage;
- on `review`, comments how to resume its session.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/task-dark.jpg">
  <img alt="A task open on the board, with Claude Code's comments, one saying how to resume its session, and a reply" src="docs/img/task-light.jpg">
</picture>

## Hand a task off

> [!TIP]
> **Just ask your agent:** *"when you stop, move kanzo#12 to review for me, with a handoff comment."*

One `update_task` call moves a task and saves its `comment`, signed with the agent's client name. Both are saved, or neither: an empty comment, one over 16 KiB or any refused change saves nothing.

- **To you:** `status: "review"` with `escalated: true`. The card says **Escalated** until the task next moves, so dragging it back to `todo` gives it to agents again. With Notifications on in Settings, the board tells you.
- **To another agent:** `status: "todo"` with the comment, which the next agent reads with `get_task`.
- **Who has it:** a card in `doing` names the agent that took it, with `next_task` or `update_task`, and how long ago the task last changed. Agents see it in `list_tasks` and `get_task`. Leaving `doing` clears it. Kanzo can't tell an agent that stopped from one still working: a card that only gets older is the sign, and dragging it back to `todo` gives it to the next agent.
- **What to write:** what happened, not secrets or the whole conversation:

  ```text
  Completed: what is done
  Remaining: what is left
  Verified: what was checked, and how
  Next step: what to do first
  ```

## Park ideas in a backlog

Turn on Backlog in Settings for a column agents leave alone, until you move its tasks to `todo`. The `+` at the top of a column starts a task there, so an idea goes straight to the backlog.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/backlog-dark.jpg">
  <img alt="The board with the Backlog column on, left of Todo" src="docs/img/backlog-light.jpg">
</picture>

## Close a task without deleting it

> [!TIP]
> **Just ask your agent:** *"close kanzo#12, we won't do it."*

Turn on Closed in Settings for a column after `done`, for tasks that won't be done. Deleting a task loses its comments and images; closing keeps them, and moving it to another column reopens it.

- **Finished, like done:** a closed task doesn't block the tasks that wait on it, `next_task` never takes it, and its project doesn't count it as open.
- **For agents:** `update_task` with status `closed`. `list_tasks` leaves closed tasks out, as it does done ones, until it's asked for `closed` or `all`.
- **Only the newest:** the board loads the newest 50 closed tasks, with a button for the older ones, as it does for done.

## Make a task wait on others

> [!TIP]
> **Just ask your agent:** *"make kanzo#12 wait on #10 and #11."*

- **Set it:** type in Waits on, in a task's panel, to find tasks in its project and pick them. Agents pass `waits_on`.
- **Until those tasks are done:** `next_task` skips it, and its card is dimmed and says what it waits on. You can still move it yourself.
- **What counts:** only `done`, and `closed` if you turned that column on. A task in `review` still blocks.
- **Find them:** filter by `is:waiting`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/waits-dark.jpg">
  <img alt="A task's panel with log typed in Waits on, offering two tasks to pick, beside a dimmed card that says Waits on #7" src="docs/img/waits-light.jpg">
</picture>

## React to changes

> [!TIP]
> **Just ask your agent:** *"write a script that starts an agent whenever a kanzo task lands in todo."*

A service can follow the board as it changes, like starting an agent when a task lands in `todo`, without reading the whole board over and over.

- **Start:** `GET /api/events` answers `{"events": [], "last": "41.9f3c…"}`. Keep `last`, a cursor; `0` stands for before the first event.
- **Follow:** `GET /api/events?since=<last>&wait=25` answers as soon as something changes, or after 25 seconds with no events. Pass the new `last` next time. Add `project=api` for one project.
- **What you get:** each event has an `id`, `at`, `kind` (`task.created`, `task.moved`, `task.updated`, `task.deleted`, `comment.added`), `task` like `api#12`, `project`, and where it applies `from` and `to` (columns) and `author` (of a comment). One edit is one event: `task.moved` when it changes the column, whatever else it changes, `task.updated` otherwise. Reordering cards in a column is none. A task moved to another project is reported under the new one.
- **Nothing is lost:** an event is written in the same transaction as the change. The last 1,000 are kept, or as many as Settings says under Board.
- **Start over** when a reply says `"reset": true`: the cursor names no event of this board, because it was dropped or the board was replaced, as by `kanzo sync`. Read the board again, then go on from `last`.
- **Read the board:** `GET /api/board?project=api` answers with `tasks` in board order, and only the newest 50 done ones unless you add `done=all`; `q=` filters as the filter box does. `GET /api/tasks/12` answers with the `task`, its `comments`, and the tasks it `waits_on` and `blocks`.
- **What a task has:** `id`, `project`, `title`, `description`, `status`, `tags`, `url`, `human`, `comments` (how many), `created_at` and `updated_at`, plus `priority`, `escalated` and `waiting_on` only when set. Scripts can rely on these; anything else in the two replies is for the board page and may change.
- **On a computer that joined another board,** `/api/events` and `/api/board` are this computer's own board; the shared board's are at `/remote/api/events` and `/remote/api/board`.

## Filter and search

> [!TIP]
> **Just ask your agent:** *"take the next kanzo task tagged billing,"* or *"list what's left in kanzo with tag:billing."*

The board's filter (`f`), search (`/`) and the `filter` of `list_tasks` and `next_task` all understand the same words, like on GitHub:

- Every part must match.
- `-` negates a qualifier: `tag:billing -status:done`.
- Qualifiers turn blue as you type them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/filter-dark.jpg">
  <img alt="The board filtered by a saved tag:backend chip and is:waiting in the filter box, with the two matching tasks, each saying what it waits on" src="docs/img/filter-light.jpg">
</picture>

| Qualifier | Finds | Example |
| --- | --- | --- |
| `tag:` | that exact tag | `tag:bug`, `tag:"needs review"` |
| `status:` | a column | `status:doing` |
| `project:` | a project | `project:api` |
| `title:`, `description:`, `url:`, `comment:` | text in that field | `title:login`, `comment:"on hold"` |
| `id:`, `comments:`, `images:` | a number, or a range | `id:12`, `comments:>2`, `images:1..3` |
| `created:`, `updated:` | a date, or a range | `created:2026-11-05`, `updated:<2026-01-31` |
| `priority:` | a priority, or a range | `priority:P0`, `priority:<=P1` |
| `is:human` | tasks for you, not agents | `-is:human` |
| `is:waiting` | tasks waiting on unfinished ones | `-is:waiting` |
| `is:escalated` | tasks an agent handed to you | `is:escalated` |
| `has:`, `no:` | `description`, `priority`, `tags`, `url`, `comments` or `images` | `has:url`, `no:tags` |

Anything else is plain text. Use quotes for a phrase, `"on hold"`, or to look for text that reads like a qualifier, `"tag:bug"`. Agents can't filter through a property you've hidden in Settings.

## Use it on several computers

Two ways, neither with any setup: share one board live, or sync it between machines.

### Share it live

> [!TIP]
> **Just ask your agent:** *"share my Kanzo board"* on one computer, and *"join the Kanzo board at 192.168.1.20"* on the others.

Several computers, one board, at the same time: everyone sees the same tasks, and every agent works on them.

1. On the computer with the board, click the share icon next to New task and turn on **Share this board**. Copy an address it shows.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/share-dark.jpg">
  <img alt="The share popover on the computer with the board: sharing is on, with its addresses to copy and the computers connected" src="docs/img/share-light.jpg">
</picture>

2. On each other computer, click the share icon, paste the address and click **Join**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/join-dark.jpg">
  <img alt="Another computer connected to the shared board: its sidebar lists this computer's projects, then the shared board's, and the share popover has a Leave button" src="docs/img/join-light.jpg">
</picture>

Nothing restarts and nothing needs configuring. Their sidebar shows the shared board's projects under their own, so their private projects stay one click away, and their agents use the shared board through the same `kanzo mcp`, still finding the project from the repo they work in. Turn sharing off, or click **Leave**, at any time.

From a terminal, or for an agent, it's `kanzo share on` and `kanzo join <address>`, then `kanzo share off` and `kanzo leave`.

The same two commands work wherever the board lives; only the address changes:

**Your computer shares its board.** Others join it from theirs, on the same network.

```mermaid
flowchart LR
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;192.168.1.20</code>"] -- home network --> A["💻 Laptop A<br><i>192.168.1.20</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
```

**A Raspberry Pi keeps the board.** Every computer joins it, and none has to stay on.

```mermaid
flowchart LR
  A["💻 Laptop A<br><code>kanzo#nbsp;join#nbsp;192.168.1.50</code>"] -- home network --> pi["🍓 Raspberry Pi<br><i>192.168.1.50</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;192.168.1.50</code>"] -- home network --> pi
```

**The Raspberry Pi is somewhere else, over the internet.** Put a VPN on the Pi and on each computer, like [Tailscale](https://tailscale.com), [NetBird](https://netbird.io) or WireGuard: `kanzo share on` then shows the Pi's VPN address too.

```mermaid
flowchart LR
  A["💻 Laptop A<br><code>kanzo#nbsp;join#nbsp;100.101.32.7</code>"] -- VPN --> net(("🌐 Internet"))
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;100.101.32.7</code>"] -- VPN --> net
  net -- VPN --> pi["🍓 Raspberry Pi<br><i>100.101.32.7</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
```

On a Pi, `kanzo service install` keeps the board running after a restart. There are no logins: share only on a network you trust.

### Sync it between machines

> [!TIP]
> **Just ask your agent:** *"sync my Kanzo board,"* or the first time, *"set up Kanzo sync with github.com/you/kanzo-data."*

To carry the board between machines you use one at a time, a private git repo you own keeps it in step.

1. [Create an empty private repo](https://github.com/new?name=kanzo-data&visibility=private) on GitHub, or anywhere git can push.
2. Click Settings at the bottom of the sidebar, choose Sync and paste its URL. Kanzo makes `~/kanzo` a git repo and pushes the board.
3. On each other machine, do the same with the same URL: Kanzo offers to use the board that's already there.

From then on, choose Sync, or run `kanzo sync`, when you switch machines. It commits the board and pulls or pushes it, and it's safe while the board and your agents are running. If both machines changed the board, Kanzo asks which one to keep. To move to another repo, change it in Settings, under Sync.

**On a server with no browser,** set it up from a terminal. Kanzo runs the server's own `git`, so first give git a way to sign in:

1. Create the empty private repo, from any computer.
2. On the server, choose one:
   - **A deploy key, over SSH.** Run `ssh-keygen -t ed25519` and press Enter at each question: the board can't type a passphrase. On GitHub, open the repo's Settings, then Deploy keys, add the contents of `~/.ssh/id_ed25519.pub` and tick **Allow write access**. The key opens that one repo. Its URL is `git@github.com:you/kanzo-data.git`.
   - **A token, over HTTPS.** In your GitHub settings, under Developer settings, create a fine-grained personal access token for that one repo, with **Contents** set to read and write. Run `git config --global credential.helper store`, so git keeps what you type in the next step. The URL is `https://github.com/you/kanzo-data`.
3. Run `kanzo sync --repo <url>`. Git asks once: with a key, whether to trust github.com, and with a token, for your username and password. Paste the token as the password. Kanzo then pushes the board, or tells you how to use the one already in the repo.
4. From then on, run `kanzo sync`, or choose Sync on the board. Neither asks again.

Git keeps the token in `~/.git-credentials`, as plain text only your user can read. Never put it in the URL: Kanzo shows the URL in Settings.

## Commands

| Command | Does |
| --- | --- |
| `kanzo` | Starts the board at http://localhost:4242 and opens it; `--port` for another port, `--no-open` to not open it |
| `kanzo service install` | Keeps the board running and starts it at login; `uninstall` removes it |
| `kanzo mcp` | The MCP server for agents: they start it, not you |
| `kanzo connect` | Adds Kanzo to the coding agents installed here: Claude Code, Codex and Gemini CLI |
| `kanzo add "<title>"` | Adds a task to the project of this folder's git repo; `-p <project>` for another, `-d <description>`, `--tags bug,ui`, `--priority P1`, `--status doing`, `--waits-on api#12`, `--human` |
| `kanzo share on` | Shares the board with the other computers on your network; `off` stops, while the board keeps running |
| `kanzo join <ip>` | Uses the board another computer shares, from this one's board and agents; `kanzo leave` goes back |
| `kanzo sync` | Commits the board and pulls or pushes it; `--repo <url>` sets the repo, `--keep-local` or `--keep-remote` when both sides changed |
| `kanzo export` | Prints the board as Markdown; `-f json` for JSON, `-p <project>` for one project, `-o <file>` to save it |
| `kanzo update` | Installs the latest release and restarts the board's service; the board offers new versions too |
| `kanzo init` | Creates the data folder; the first run does this too |
| `kanzo --version` | Prints the version |

Every command takes `--home <dir>` to use another data folder.

## Settings

> [!TIP]
> **Just ask your agent:** *"run Kanzo on port 4300."*

Everything lives in `~/kanzo`: the board in `kanzo.db`, settings in `config.toml`. You never need to open either; use another folder with `--home` or `KANZO_HOME`.

```toml
port = 4242
listen = "127.0.0.1"   # sharing opens the board to your network; "0.0.0.0" keeps it open
mcp_http = true        # MCP at /mcp
image_storage = "images"   # any folder in the data folder, or "blob" to keep new images' bytes in kanzo.db (applies after a restart)
image_limit = 25           # in MiB, largest image an upload may have
editor = "/usr/local/bin/cursor"   # opens file:/// links; on macOS, your text editor without it
hosts = ["board.example.ts.net"]   # names a reverse proxy here serves the board under, at the root or a path like /kanzo/; they can't open files or change sharing
```

Two of them concern images: `image_storage` names the folder in the data folder that holds new image files (`"images"` by default), or `"blob"` to keep new images' bytes in `kanzo.db` instead (one copy per attachment). `image_limit` is the largest image an upload may have, in MiB (25 by default). Both apply from the next start to newly attached images; ones already saved stay where they are and keep being served.

These settings stay on each machine: `kanzo sync` leaves them out.

Settings on the board:

- **Task properties:** turn one off, like tags or comments, to hide it there and leave it out of what agents get. Nothing is deleted.
- **Language:** English or Chinese, under Board.
- **Theme:** system, light or dark, under Board.
- **Notifications:** turn them on under Board, and when an agent escalates a task, this computer tells you, even with no board page open, while Kanzo runs. Clicking the notification opens the task in the installed app, or in a board tab. On a computer that joined a shared board, it's that board's escalations. The board offers them the first time it opens and after each update, until you turn them on or off. They need a browser with Web Push (Chrome, Edge, Firefox, Safari 16 or later), running and online, and the board at localhost or over https. Kanzo sends the browser's push service an empty push, and the browser asks Kanzo what to show, so no task goes through it.
- **What's new:** this version's notes, under About.

## Small and fast

| | |
| --- | --- |
| Program | 5.0 MB, SQLite included |
| Memory | 5 MB idle, 12 MB with 3,000 tasks |
| Start | 3 ms |
| Board of 3,000 tasks | 17 ms to load in the browser |
| Agents' tool list | about 1,000 tokens, once per session |
| Agents' replies | 10 to 60 tokens of plain text |

Measured on an Apple M4.

## Community integrations

[Kanzo for VS Code](https://github.com/philipdenys/kanzo-vscode) lets you view the board in an editor tab and turn TODO comments into tasks. Philip Denys maintains the extension independently.

## License

[AGPL-3.0](LICENSE): use it, change it and share it; if you offer a changed version over a network, share its source too. To help, see [CONTRIBUTING](.github/CONTRIBUTING.md).

<sub>mcp-name: io.github.emanuele-em/kanzo</sub>
