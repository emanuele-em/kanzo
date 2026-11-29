## 0.4.3

### New features

- Tasks have a priority, P0 to P3, that people set on the board and agents set over MCP, in place of tags like `P1` (thanks @tony199555). ([#88](https://github.com/emanuele-em/kanzo/pull/88))
- With Notifications on in Settings, this computer tells you when an agent escalates a task, like **api#12 needs you**, even with no board page open. ([#89](https://github.com/emanuele-em/kanzo/pull/89), [#92](https://github.com/emanuele-em/kanzo/pull/92))
- An agent can change a task's status and leave its handoff comment in one `update_task` call, and hands a task to you with `escalated: true` (thanks @matkarimov099). ([#58](https://github.com/emanuele-em/kanzo/pull/58))
- Agents can move a task to another project with `update_task` (thanks @81Vm3). ([#73](https://github.com/emanuele-em/kanzo/pull/73))
- A computer that joined a shared board shows both boards in its sidebar, and its own board keeps working while the shared one is off. ([#75](https://github.com/emanuele-em/kanzo/pull/75))
- `GET /api/events` reports board changes as they happen, so a service can follow the board, like starting an agent when a task lands in a column (thanks @yedoma-labs-developer, and @luislobo14rap for the idea). ([#80](https://github.com/emanuele-em/kanzo/pull/80))
- A `hosts` setting in `config.toml` lets the board run behind a reverse proxy like `tailscale serve` or Caddy (thanks @guusvw). ([#71](https://github.com/emanuele-em/kanzo/pull/71))
- Settings → Board picks a light, dark or system theme (thanks @ayarulin). ([#60](https://github.com/emanuele-em/kanzo/pull/60))
- A task's project is picked from the board's own menu, with each project's color, in place of the system's list (thanks @81Vm3). ([#74](https://github.com/emanuele-em/kanzo/pull/74))
- The board works in a sandboxed frame, like Hermes Desktop's plugin pages: it asks you to confirm in the page itself, not in a browser dialog (thanks @0sahil). ([#70](https://github.com/emanuele-em/kanzo/pull/70))
- A Kanzo installed with Homebrew leaves updating to `brew upgrade kanzo`, and says a new version is out only once Homebrew has it. ([#91](https://github.com/emanuele-em/kanzo/pull/91))

### Bug fixes

- Fixed the x64 Linux release crashing with "Illegal instruction" on CPUs without AVX2, like the Celeron J3355 (thanks @ytellaa and @VoxMachina1). ([#68](https://github.com/emanuele-em/kanzo/pull/68))
- Each release now runs the x64 Linux program on an emulated CPU without AVX before it's published, to catch that crash (thanks @compiler-segfault). ([#87](https://github.com/emanuele-em/kanzo/pull/87))
- Fixed repo links always going to GitHub, even for a project linked to a GitLab repo (thanks @thfaix). ([#85](https://github.com/emanuele-em/kanzo/pull/85))
- Fixed the board not loading at all on Safari 13.1, Chrome 80 and Firefox 78 since 0.4.1. ([#90](https://github.com/emanuele-em/kanzo/pull/90))

### Docs

- The README is now in Turkish too (thanks @lprvy). ([#69](https://github.com/emanuele-em/kanzo/pull/69))
- The README is now in Japanese too (thanks @eltociear). ([#79](https://github.com/emanuele-em/kanzo/pull/79))
- The README pictures show the shared board's sidebar, in the style of kanzo.space. ([#77](https://github.com/emanuele-em/kanzo/pull/77), [e553bca](https://github.com/emanuele-em/kanzo/commit/e553bca))

### Dependencies

- Updated rmcp to 3.11.0, rusqlite to 0.43.0, clap to 4.6.9 and toml to 1.2.1. ([#65](https://github.com/emanuele-em/kanzo/pull/65), [#83](https://github.com/emanuele-em/kanzo/pull/83))
