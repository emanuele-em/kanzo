<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/kanzo-dark.jpg">
    <img alt="kanzo：给你和你的编程智能体用的迷你看板" src="docs/img/kanzo-light.jpg">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/emanuele-em/kanzo/actions/workflows/ci.yml"><img src="https://github.com/emanuele-em/kanzo/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/kanzo"><img src="https://img.shields.io/crates/v/kanzo" alt="crates.io"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
</p>

<p align="center">
  <a href="README.md">English</a> | 简体中文 | <a href="README.tr.md">Türkçe</a> | <a href="README.ja.md">日本語</a>
</p>

Kanzo 把浏览器里的看板和 MCP 服务器装进一个 5.0 MB 的程序，让你和你的编程智能体处理同一批任务：可以在一台电脑上，也可以让多台电脑共享一个看板。无需账号，无需服务器，无需配置：运行 `kanzo` 就能用。

你永远不用手动编辑文件。所有操作都在这三个地方完成：

- **看板**，在浏览器里，给你用；
- **MCP**，给智能体用：它们领取任务、移动卡片、发表评论；
- **`kanzo` 命令**，给终端和脚本用。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/board-dark.gif">
  <img alt="Kanzo 看板：智能体移动卡片，你在一旁看着；⌘K 在所有项目中查找任务；让一个任务等待另一个任务；拖动两个选中的任务；列表按状态分组显示任务；折叠侧边栏；笔记本 A 共享看板，笔记本 B 加入，共享的项目显示在它自己的项目下方" src="docs/img/board-light.gif">
</picture>

## 安装

> [!TIP]
> **直接告诉你的智能体：** *“从 github.com/emanuele-em/kanzo 安装 Kanzo。”*

```sh
curl -LsSf https://github.com/emanuele-em/kanzo/releases/latest/download/kanzo-installer.sh | sh
```

适用于 macOS 和 Linux，包括所有型号的树莓派。在 Windows 上，请在 PowerShell 中运行：

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/emanuele-em/kanzo/releases/latest/download/kanzo-installer.ps1 | iex"
```

两种方式都会把 Kanzo 加入 `PATH`，对之后新打开的终端生效。要在当前终端使用，请运行 `source $HOME/.cargo/env`（fish 中为 `env.fish`），或者打开一个新终端。

也可以从[最新版本](https://github.com/emanuele-em/kanzo/releases/latest)下载 Windows zip，把 `kanzo.exe` 放到 `PATH` 中名为 `bin` 的文件夹里，比如 `%USERPROFILE%\.cargo\bin`：只有放在这里，看板才能自行更新。

在 macOS 和 Linux 上也可以用 Homebrew 安装，之后用 `brew upgrade kanzo` 更新：

```sh
brew install kanzo
```

每个版本都由 GitHub 签名：可以用 `gh attestation verify <file> --repo emanuele-em/kanzo` 校验下载的文件。也可以用 Cargo 安装：

```sh
cargo install kanzo
```

## 启动

> [!TIP]
> **直接告诉你的智能体：** *“启动 Kanzo，并让它在登录时保持运行。”*

```sh
kanzo
```

看板会在 http://localhost:4242 打开。这就是全部配置：首次运行时会创建 `~/kanzo`，整个看板都存放在里面。

| 按键 | 作用 |
| --- | --- |
| `n` | 新建任务 |
| `/` 或 `⌘K` | 搜索所有项目 |
| `f` | 筛选看板；`↵` 保留筛选条件 |
| `Tab` | 跳到描述 |
| `⌘↵` | 保存并关闭 |
| `Esc` | 在描述或标签中保留已输入的内容；在其他字段中取消 |

## 使用看板

> [!TIP]
> **直接告诉你的智能体：** *“把 kanzo#12 标记为人工任务，并把它的 URL 设为 github.com/acme/api/pull/482。”*

- **从终端添加：** `kanzo add "Fix the login redirect"` 会把任务加到当前文件夹的 git 仓库所对应的项目里，和智能体的做法一样；如果这台电脑加入了共享看板，任务会加到共享看板上。用 `-p api` 指定项目。
- **选择任务：** `⌘`-点击任务，或在看板空白处拖动，然后一起移动、加标签或删除。拖动其中一个，其余的会跟着移动。
- **列表视图：** 列表图标会把同样的任务显示成可排序、可分组的行。
- **人工任务：** 把任务标记为“人工”后，智能体会把它留给你。人物图标只显示这些任务。
- **优先级：** 给任务设 P0（最高）到 P3。智能体先领取优先级高的任务；没有优先级的任务按 P2 算，所以不设优先级的看板和以前一样。列表可以按优先级排序和分组。智能体通过 `priority` 设置。在设置中关闭“优先级”后，智能体又会按列中的顺序领取任务。
- **图片：** 粘贴或拖放到任务或评论中。智能体通过路径附加文件：在 `create_task`、`update_task` 或 `add_comment` 的 `images` 参数中传入以逗号分隔的 PNG、JPEG、GIF 或 WebP 文件路径（每个至多 `image_limit` MiB，默认 25 MiB）；`file://` 链接也可以使用。在共享看板上，文件会在智能体的电脑上读取后再上传。
- **移到其他项目：** 在任务面板中选择项目。编号不变，`api#12` 会变成 `web#12`。智能体通过 `project` 移动。
- **链接：** 给任务设置 URL，比如它的拉取请求，就能从卡片上打开。智能体通过 `url` 设置。
- **文件：** 描述或评论中的 `[name](file:///path)` 会在你的编辑器中打开。
- **任务面板：** 拖动左边缘可调整大小，也可以展开到整个窗口。双击边缘可恢复。
- **侧边栏：** 搜索旁边的面板按钮可以把它折叠成图标。拖动项目可以调整列表顺序，对共享看板上的所有人生效。没有未完成任务的项目可以在它的 **⋯** 菜单里**封存**：它会移到其他项目下方折叠的**已封存**分组，任务都保留；在它重新有未完成任务之前，智能体的 `list_projects` 不会列出它。**取消封存**可以把它放回去。
- **应用：** 在 Chrome 或 Edge 中，点击侧边栏底部的 **Install app**，可以把看板变成独立的应用。`⌘1`–`⌘8` 选择项目，`⌘9` 选择最后一个，`⌘0` 选择全部。在 macOS 上，之后运行 `kanzo` 会打开这个应用而不是标签页（使用默认端口时）。
- **更新：** 有新版本时，侧边栏会提示。点一下即可安装。

## 连接智能体

> [!TIP]
> **直接告诉你的智能体：** *“把 Kanzo 添加为你的 MCP 服务器，”* 然后重启它。

```sh
kanzo connect
```

它会把 Kanzo 添加到已安装的 Claude Code、Codex 和 Gemini CLI，每个都通过它自己的命令。可以随时再运行：已经有 Kanzo 的智能体不会被改动。也可以手动添加：

```sh
claude mcp add kanzo --scope user -- kanzo mcp   # Claude Code
codex mcp add kanzo -- kanzo mcp                 # Codex
gemini mcp add --scope user kanzo kanzo mcp      # Gemini CLI
```

其他 MCP 客户端：运行 `kanzo mcp`（Raycast 这类应用需要完整路径，可通过 `which kanzo` 获取），或者使用运行中的看板地址 `http://localhost:4242/mcp`。

然后告诉它：*“从 kanzo 领取下一个任务并完成它。”* 智能体会：

- 根据所在仓库的 git remote 找到项目；可以在项目的 ⋯ 菜单中关联更多仓库；
- 把卡片移到 `doing`，并在工作时发表评论；
- 到 `review` 时，在评论中说明如何恢复它的会话。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/task-dark.jpg">
  <img alt="看板上打开的一个任务，里面有 Claude Code 的评论（其中一条说明如何恢复会话）和一条回复" src="docs/img/task-light.jpg">
</picture>

## 交接任务

> [!TIP]
> **直接告诉你的智能体：** *“停下来时，把 kanzo#12 移到 review 交给我，并留下交接评论。”*

一次 `update_task` 调用就能移动任务并保存它的 `comment`，评论以智能体的客户端名称署名。两者要么都保存，要么都不保存：评论为空、超过 16 KiB，或任何改动被拒绝时，什么都不会保存。

- **交给你：** `status: "review"` 加 `escalated: true`。在任务下一次移动之前，卡片会显示 **已升级**；所以把它拖回 `todo`，智能体就能再接手。在设置中打开“通知”后，看板会通知你。
- **交给另一个智能体：** `status: "todo"` 加评论，下一个智能体用 `get_task` 读取。
- **谁在处理：** `doing` 中的卡片会显示领取它的智能体（通过 `next_task` 或 `update_task`），以及任务上次变更是多久之前。智能体在 `list_tasks` 和 `get_task` 中也能看到。离开 `doing` 时清除。Kanzo 无法分辨已停止的智能体和仍在工作的智能体：卡片越来越旧就是信号，把它拖回 `todo` 就交给下一个智能体。
- **写什么：** 写发生了什么，不要写机密或整段对话：

  ```text
  Completed: 已完成的内容
  Remaining: 还剩什么
  Verified: 检查了什么、怎么检查的
  Next step: 先做什么
  ```

## 把想法放进暂存列

在设置中打开“暂存列”，就会多出一列智能体不会碰的任务，直到你把它们移到 `todo`。点列顶部的 `+` 就在该列新建任务，想法可以直接放进暂存列。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/backlog-dark.jpg">
  <img alt="打开暂存列后的看板，它位于待办的左侧" src="docs/img/backlog-light.jpg">
</picture>

## 关闭任务而不删除它

> [!TIP]
> **直接告诉你的智能体：** *“关闭 kanzo#12，我们不做了。”*

在设置中打开“关闭列”，`done` 之后就会多出一列，用来放不会去做的任务。删除任务会丢掉它的评论和图片；关闭则会保留，把它移到别的列就重新打开了。

- **和完成一样算结束：** 已关闭的任务不会阻塞等待它的任务，`next_task` 不会领取它，所属项目也不把它算作未完成。
- **对智能体：** 用 `update_task` 把状态设为 `closed`。`list_tasks` 和对待已完成任务一样不列出已关闭的任务，除非指定 `closed` 或 `all`。
- **只显示最新的：** 和完成列一样，看板只加载最新的 50 个已关闭任务，更早的可以点按钮查看。

## 让任务等待其他任务

> [!TIP]
> **直接告诉你的智能体：** *“让 kanzo#12 等待 #10 和 #11。”*

- **设置：** 在任务面板的 Waits on 中输入内容，查找并选择同一项目中的任务。智能体通过 `waits_on` 传入。
- **在这些任务完成之前：** `next_task` 会跳过它，它的卡片会变暗并显示在等待什么。你仍然可以手动移动它。
- **怎样算完成：** 只有 `done` 才算；如果打开了关闭列，`closed` 也算。处于 `review` 的任务仍会阻塞。
- **查找：** 用 `is:waiting` 筛选。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/waits-dark.jpg">
  <img alt="任务面板的 Waits on 中输入了 log，列出两个可选任务；旁边是一张变暗的卡片，显示 Waits on #7" src="docs/img/waits-light.jpg">
</picture>

## 响应变化

> [!TIP]
> **直接告诉你的智能体：** *“写一个脚本，每当有 kanzo 任务进入 todo 时就启动一个智能体。”*

服务可以跟随看板的变化做出反应，例如任务进入 `todo` 时启动一个智能体，而不必一遍遍读取整个看板。

- **开始：** `GET /api/events` 返回 `{"events": [], "last": "41.9f3c…"}`。记住游标 `last`；`0` 表示第一个事件之前。
- **跟随：** `GET /api/events?since=<last>&wait=25` 一有变化就返回，25 秒内没有事件也会返回。下次传入新的 `last`。加上 `project=api` 只看一个项目。
- **内容：** 每个事件有 `id`、`at`、`kind`（`task.created`、`task.moved`、`task.updated`、`task.deleted`、`comment.added`）、`task`（如 `api#12`）、`project`，适用时还有 `from` 和 `to`（列）以及评论的 `author`。一次编辑就是一个事件：改变了列就是 `task.moved`（无论还改了什么），否则是 `task.updated`。在同一列内调整顺序不算事件。任务移到另一个项目时，按新项目报告。
- **不会丢失：** 事件与变更写在同一个事务里。保留最近 1,000 个，或按“看板”设置里的数量。
- 回复中出现 `"reset": true` 时**重新开始**：游标不对应此看板的任何事件，因为它已被丢弃，或看板已被替换（例如 `kanzo sync`）。重新读取看板，然后从 `last` 继续。
- **在加入了另一个看板的电脑上，** `/api/events` 是本电脑自己的看板；共享看板的事件在 `/remote/api/events`。

## 筛选和搜索

> [!TIP]
> **直接告诉你的智能体：** *“领取下一个带 billing 标签的 kanzo 任务，”* 或 *“用 tag:billing 列出 kanzo 中剩下的任务。”*

看板的筛选（`f`）、搜索（`/`），以及 `list_tasks` 和 `next_task` 的 `filter` 都使用同样的语法，和 GitHub 类似：

- 每个部分都必须匹配。
- `-` 表示排除某个限定符：`tag:billing -status:done`。
- 输入限定符时，它会变成蓝色。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/filter-dark.jpg">
  <img alt="看板按已保存的 tag:backend 条件和筛选框中的 is:waiting 筛选，显示两个匹配的任务，每个任务都显示在等待什么" src="docs/img/filter-light.jpg">
</picture>

| 限定符 | 查找 | 示例 |
| --- | --- | --- |
| `tag:` | 完全相同的标签 | `tag:bug`, `tag:"needs review"` |
| `status:` | 某一列 | `status:doing` |
| `project:` | 某个项目 | `project:api` |
| `title:`, `description:`, `url:`, `comment:` | 该字段中的文字 | `title:login`, `comment:"on hold"` |
| `id:`, `comments:`, `images:` | 一个数字或范围 | `id:12`, `comments:>2`, `images:1..3` |
| `created:`, `updated:` | 一个日期或范围 | `created:2026-11-05`, `updated:<2026-01-31` |
| `priority:` | 一个优先级或范围 | `priority:P0`, `priority:<=P1` |
| `is:human` | 留给你而不是智能体的任务 | `-is:human` |
| `is:waiting` | 正在等待未完成任务的任务 | `-is:waiting` |
| `is:escalated` | 智能体交给你的任务 | `is:escalated` |
| `has:`, `no:` | `description`、`priority`、`tags`、`url`、`comments` 或 `images` | `has:url`, `no:tags` |

其他内容都按普通文本处理。用引号表示短语，如 `"on hold"`，或者查找看起来像限定符的文本，如 `"tag:bug"`。智能体无法通过你在设置中隐藏的属性进行筛选。

## 在多台电脑上使用

有两种方式，都不需要任何配置：实时共享一个看板，或者在电脑之间同步。

### 实时共享

> [!TIP]
> **直接告诉你的智能体：** 在一台电脑上说 *“共享我的 Kanzo 看板”*，在其他电脑上说 *“加入 192.168.1.20 上的 Kanzo 看板”*。

多台电脑，一个看板，同时使用：所有人看到相同的任务，所有智能体都在上面工作。

1. 在存放看板的电脑上，点击“新建任务”旁边的共享图标，打开 **共享此看板**。复制它显示的一个地址。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/share-dark.jpg">
  <img alt="存放看板的电脑上的共享弹窗：共享已打开，显示可复制的地址和已连接的电脑" src="docs/img/share-light.jpg">
</picture>

2. 在其他每台电脑上，点击共享图标，粘贴地址，然后点击 **加入**。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/join-dark.jpg">
  <img alt="另一台电脑已连接到共享看板：侧边栏先列出本电脑的项目，再列出共享看板的项目，共享弹窗中有一个“离开”按钮" src="docs/img/join-light.jpg">
</picture>

不用重启，也不用配置。它们的侧边栏会在自己的项目下方显示共享看板的项目，私有项目仍然一键可达；它们的智能体通过同样的 `kanzo mcp` 使用它，仍然根据所在仓库找到项目。你可以随时关闭共享，或点击 **离开**。

在终端中，或者对智能体来说，命令是 `kanzo share on` 和 `kanzo join <address>`，然后是 `kanzo share off` 和 `kanzo leave`。

无论看板放在哪里，都是这两条命令，只有地址不同：

**你的电脑共享看板。** 同一网络中的其他电脑从自己那边加入。

```mermaid
flowchart LR
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;192.168.1.20</code>"] -- home network --> A["💻 Laptop A<br><i>192.168.1.20</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
```

**树莓派存放看板。** 每台电脑都加入它，哪台都不必一直开机。

```mermaid
flowchart LR
  A["💻 Laptop A<br><code>kanzo#nbsp;join#nbsp;192.168.1.50</code>"] -- home network --> pi["🍓 Raspberry Pi<br><i>192.168.1.50</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;192.168.1.50</code>"] -- home network --> pi
```

**树莓派在别处，通过互联网访问。** 在树莓派和每台电脑上安装 VPN，比如 [Tailscale](https://tailscale.com)、[NetBird](https://netbird.io) 或 WireGuard：这样 `kanzo share on` 也会显示树莓派的 VPN 地址。

```mermaid
flowchart LR
  A["💻 Laptop A<br><code>kanzo#nbsp;join#nbsp;100.101.32.7</code>"] -- VPN --> net(("🌐 Internet"))
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;100.101.32.7</code>"] -- VPN --> net
  net -- VPN --> pi["🍓 Raspberry Pi<br><i>100.101.32.7</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
```

在树莓派上，`kanzo service install` 能让看板在重启后继续运行。没有登录机制：请只在可信的网络里共享。

### 在电脑之间同步

> [!TIP]
> **直接告诉你的智能体：** *“同步我的 Kanzo 看板，”* 或者第一次时说 *“用 github.com/you/kanzo-data 设置 Kanzo 同步。”*

如果你轮流使用几台电脑，可以用一个你自己的私有 git 仓库让看板保持一致。

1. 在 GitHub 或任何支持 git push 的地方[新建一个空的私有仓库](https://github.com/new?name=kanzo-data&visibility=private)。
2. 点击侧边栏底部的“设置”，选择 Sync，粘贴仓库 URL。Kanzo 会把 `~/kanzo` 变成 git 仓库并推送看板。
3. 在其他每台电脑上，用同一个 URL 重复这一步：Kanzo 会询问是否使用已有的看板。

之后每次换电脑时，选择 Sync 或运行 `kanzo sync`。它会提交看板并拉取或推送，在看板和智能体运行时也能安全使用。如果两台电脑都改动了看板，Kanzo 会询问保留哪一个。要换一个仓库，请到设置的 Sync 中修改。

**在没有浏览器的服务器上，**请在终端里设置。Kanzo 使用服务器自己的 `git`，所以先让 git 能够登录：

1. 在任意一台电脑上新建空的私有仓库。
2. 在服务器上，任选一种方式：
   - **通过 SSH 使用部署密钥。**运行 `ssh-keygen -t ed25519`，每个问题都直接按回车：看板无法输入密码短语。在 GitHub 上打开该仓库的 Settings，进入 Deploy keys，添加 `~/.ssh/id_ed25519.pub` 的内容，并勾选 **Allow write access**。这把密钥只能访问这一个仓库。仓库 URL 是 `git@github.com:you/kanzo-data.git`。
   - **通过 HTTPS 使用令牌。**在你的 GitHub 设置的 Developer settings 中，为这一个仓库创建一个 fine-grained personal access token，并把 **Contents** 设为读写。运行 `git config --global credential.helper store`，让 git 保存你在下一步输入的内容。仓库 URL 是 `https://github.com/you/kanzo-data`。
3. 运行 `kanzo sync --repo <url>`。Git 只会询问一次：使用密钥时，询问是否信任 github.com；使用令牌时，询问用户名和密码。把令牌粘贴为密码。随后 Kanzo 会推送看板，或告诉你如何使用仓库中已有的看板。
4. 之后运行 `kanzo sync`，或在看板上选择 Sync。两者都不会再询问。

Git 把令牌以明文保存在 `~/.git-credentials` 中，只有你的用户可以读取。绝不要把令牌写进 URL：Kanzo 会在设置中显示这个 URL。

## 命令

| 命令 | 作用 |
| --- | --- |
| `kanzo` | 在 http://localhost:4242 启动并打开看板；`--port` 指定其他端口，`--no-open` 不打开 |
| `kanzo service install` | 让看板保持运行并在登录时启动；`uninstall` 移除 |
| `kanzo mcp` | 给智能体用的 MCP 服务器：由它们启动，不用你启动 |
| `kanzo connect` | 把 Kanzo 添加到这台电脑上已安装的编程智能体：Claude Code、Codex 和 Gemini CLI |
| `kanzo add "<title>"` | 把任务加到当前文件夹的 git 仓库所对应的项目里；`-p <project>` 指定其他项目，还有 `-d <description>`、`--tags bug,ui`、`--priority P1`、`--status doing`、`--waits-on api#12`、`--human` |
| `kanzo share on` | 把看板共享给网络中的其他电脑；`off` 停止共享，看板继续运行 |
| `kanzo join <ip>` | 让这台电脑的看板和智能体使用另一台电脑共享的看板；`kanzo leave` 退回 |
| `kanzo sync` | 提交看板并拉取或推送；`--repo <url>` 设置仓库，两边都有改动时用 `--keep-local` 或 `--keep-remote` |
| `kanzo export` | 以 Markdown 输出看板；`-f json` 输出 JSON，`-p <project>` 只输出一个项目，`-o <file>` 保存到文件 |
| `kanzo update` | 安装最新版本并重启看板服务；看板也会提示新版本 |
| `kanzo init` | 创建数据文件夹；首次运行时也会创建 |
| `kanzo --version` | 输出版本号 |

每个命令都接受 `--home <dir>`，用来指定其他数据文件夹。

## 设置

> [!TIP]
> **直接告诉你的智能体：** *“在 4300 端口运行 Kanzo。”*

所有内容都在 `~/kanzo` 里：看板在 `kanzo.db`，设置在 `config.toml`。你不需要打开它们；可以用 `--home` 或 `KANZO_HOME` 指定其他文件夹。

```toml
port = 4242
listen = "127.0.0.1"   # 共享会把看板开放给你的网络；"0.0.0.0" 会让它一直开放
mcp_http = true        # MCP 地址为 /mcp
image_storage = "images"   # 数据文件夹中的任意文件夹，或 "blob" 将新图片字节保存在 kanzo.db 中（重启后生效）
image_limit = 25           # 单位 MiB，上传图片的上限
editor = "/usr/local/bin/cursor"   # 用来打开 file:/// 链接；在 macOS 上不设置时使用你的文本编辑器
hosts = ["board.example.ts.net"]   # 本机反向代理对外使用的名称，可在根路径或 /kanzo/ 这样的子路径下；通过它们访问时不能打开文件或更改共享
```

其中两个与图片有关：`image_storage` 指定数据文件夹中存放新图片文件的文件夹（默认 `"images"`）；指定 `"blob"` 时，新附件的字节会改为存入 `kanzo.db`（每个附件一份副本）。`image_limit` 是上传图片的最大值，单位 MiB（默认 25 MiB）。两者都从下次启动起作用于新附加的图片；已保存的图片保持原样，仍可继续提供。

这些设置只保存在各自的电脑上：`kanzo sync` 不会同步它们。

看板上的设置：

- **任务属性：** 关掉一项，比如标签或评论，它就会在看板上隐藏，智能体也拿不到它。内容不会被删除。
- **界面语言：** 英文或中文，在“看板”下。
- **主题：** 跟随系统、浅色或深色，在“看板”下。
- **通知：** 在“看板”下打开后，智能体把任务升级给你时，只要 Kanzo 在运行，即使没有打开任何看板页面，这台电脑也会通知你。点击通知会在已安装的应用或看板标签页中打开该任务。在加入了共享看板的电脑上，通知的是那个看板上的升级。看板第一次打开时和每次更新后都会询问是否打开，直到你打开或关闭它。需要支持 Web Push 的浏览器（Chrome、Edge、Firefox、Safari 16 及以上），浏览器需在运行且联网，看板需通过 localhost 或 https 打开。Kanzo 向浏览器的推送服务发送一条空推送，浏览器再向 Kanzo 询问要显示什么，所以任务内容不会经过推送服务。
- **更新内容：** 当前版本的说明，在“关于”下。

## 小而快

| | |
| --- | --- |
| 程序 | 5.0 MB，包含 SQLite |
| 内存 | 空闲时 5 MB，3,000 个任务时 12 MB |
| 启动 | 3 ms |
| 3,000 个任务的看板 | 在浏览器中加载 17 ms |
| 智能体的工具列表 | 约 1,000 tokens，每个会话一次 |
| 智能体的回复 | 10 到 60 tokens 的纯文本 |

在 Apple M4 上测量。

## 社区集成

[Kanzo for VS Code](https://github.com/philipdenys/kanzo-vscode) 支持在编辑器标签页中查看看板，并将 TODO 注释转为任务。该扩展由 Philip Denys 独立维护。

## 许可证

[AGPL-3.0](LICENSE)：可以使用、修改和分享；如果你通过网络提供修改后的版本，也要分享它的源代码。想要参与，请看 [CONTRIBUTING](.github/CONTRIBUTING.md)。

<sub>mcp-name: io.github.emanuele-em/kanzo</sub>
