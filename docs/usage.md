# Usage

This guide covers the window, the command line, headless mode, sessions and MCP servers. The research and implementation workflows have a guide of their own: [workflows.md](workflows.md).

## The window

```bash
crest ~/src/proyecto  # workspace = ~/src/proyecto (or --workspace ~/src/proyecto)
crest .               # workspace = current directory
crest                 # no project: a new chat with no directory (--pick: the project picker)
```

The window opens full screen (maximized on Windows); `app.opt.window` in the global `init.lua` makes it open maximized or as a window of a given size ([themes.md](themes.md#window-mode)), and `F11` (`Ctrl+Cmd+F` on macOS; action `window.fullscreen`) toggles full screen at any time. On X11 it opens as a normal window and requests full screen (or maximized) after the first frame; if the compositor refuses, it stays centered at 1280×800 (or the size you set). The title is `crest — <directory>`. The colors come from a **theme**: TwoCrest (the palette of [twocrest.mx](https://twocrest.mx): ink, paper, a coral accent and amber) dark by default, TwoCrest light, or any theme in the `themes/` folder of your config, such as the Neovim favourites the installers put there. `/theme` previews them as you move through the list and saves your pick; `app.opt.theme` fixes one ([themes.md](themes.md)). The window uses a single monospace font: JetBrains Mono if installed, otherwise the system monospace font. An empty session shows the TwoCrest mark and the keys to start with.

```text
┌──────────────┬───────────────────────────────────────────────┐
│ tree         │ timeline: blocks (text, tools, diffs,         │
│ (Ctrl+G e,   │ charts, tables, Mermaid, markdown, shell...)  │
│  hidden      │                                               │
│  by default) │                                               │
│              ├───────────────────────────────────────────────┤
│              │ ❯ multi-line prompt (/ opens the palette)     │
│              ├───────────────────────────────────────────────┤
│              │ ▲▲ │ model │ ask │ $0.00   ⟨notice⟩ main ~2 │ project │
└──────────────┴───────────────────────────────────────────────┘
```

From left to right, the status bar shows:

- the crest mark;
- the model of the current or last turn;
- the permission mode;
- the session cost;
- on the right, the git branch and its changes when the workspace is a repository (`main +1 ~2 ?3 ↑1`: staged, modified, untracked, conflicted, ahead and behind its upstream; green when clean, amber with changes, red with conflicts), refreshed at start, after each turn or command and every 5 seconds;
- the workspace.

Notices (for example `retrying in 2.0s (attempt 2)`, `opus failed, using sonnet` or a model fallback) stay for 6 s.

**The information mark.** An error or warning notice does not vanish with the status bar: it is also kept. A small round mark floats at the bottom-right corner of the window, just above the status bar (it takes no room and moves nothing; the status bar keeps its own text). When a notice is kept, or a step finishes in under 150 ms (too quick for the activity line, which never shows it), that one entry first shows as a **toast** next to the mark for 3 s, then waits behind the mark. The mark appears only when something waits; it shows how many notices are kept (red when one is an error, amber otherwise), or an `i` when only quick steps wait. Click it to open a panel listing the kept notices, newest first, each with its own **Dismiss** button (the others stay), and under them the recent quick steps (`Working · 20 ms`, read-only, at most 50). `Esc`, a click elsewhere, or the mark again closes the panel; dismissing the last notice of an otherwise empty panel closes it. Plain information notices still clear after 6 s and are not kept. Nothing is saved between sessions.

Each prompt runs as a **turn**, and only one turn runs at a time. While crest works (a turn, or a command such as `/research` or `/implement` running up to its next question) a line above the prompt says so: a spinner, the stage, what is going on now (the model a stage asks, a tool call, a check) and the elapsed time. If you send a prompt meanwhile, it is **queued**: the queued prompts are listed under that line and sent one by one when crest is free. `Up` in an empty prompt takes the last queued one back to edit it (empty the prompt to drop it). `Ctrl+C` in an empty prompt interrupts the turn, or the running command (`/research`, `/implement`, `/!cmd`...), and clears the queue. An interrupted flow stays saved at its last checkpoint: `/research resume` or `/implement resume` continues it. `Ctrl+G Ctrl+C` interrupts too, without touching the prompt, and `Ctrl+G u` takes the last queued prompt back like `Up`. `Ctrl+Q` (`Cmd+Q` on macOS) or `/q` quits crest; while a turn runs the first one only warns, and a second one within 3 s quits. `F11` (`Ctrl+Cmd+F` on macOS) toggles full screen. Both keys are in the keymap (`app.quit`, `window.fullscreen`), so they can be remapped, and they also work over the pickers, dialogs and the project picker.

### Welcome tour (`/tour`)

The first time crest opens (once the key dialog, if any, is out of the way) a short tour walks the window in five steps: **New chat** and the chats sidebar, the timeline, the prompt and the `/` commands, each pointed at on the screen with **Next** and **Back**; `Esc` or **Exit** closes it at any step. crest remembers the tour version you saw in `preferences.json`, so it does not come back on its own; `/tour` replays it whenever you want, and a new version of the tour opens once more after an update.

### Typing, commands and shortcuts

There are no modes: the prompt is always ready to type (a multi-line editor, up to 8 rows before it scrolls).

- `Enter` sends the prompt; `Shift+Enter` adds a line.
- A line that starts with `/` is a **command** (`/model opus`, `/research …`). To send a prompt that starts with a slash, double it: `//etc/hosts` sends `/etc/hosts`.
- Typing `/` opens the **command palette** above the prompt. A `/` alone lists the command **groups** (Chat, Flows, Stages, Model & permissions, Workspace, App, and one `Plugin · <name>` per plugin that registers commands) with their command names and counts: `Enter`, `→` or `Tab` open the chosen group, and `←` (or `Backspace`, which keeps the slash) goes back to the groups. Typing a name after the slash filters every command from all groups, each row tagged with its group, and a full command name or alias still runs as before. In a list of commands: `↑`/`↓` choose, `Tab` completes, `Enter` runs the chosen command (or, when it needs an argument, completes it up to there: `/implement ` waits for the Spec), `Esc` hides it. The palette and the `@`, `/model` and `/theme` popups also hide when you click outside the prompt or move the focus away from it; typing shows them again. They show eight rows at a time: `↑`/`↓` reach every entry (the rows scroll with the choice, wrapping around at the ends), the wheel scrolls them too, and the footer says which rows are shown and how many more there are (`1–8 of 20 · 12 more`).
- **Shortcuts** are chords (`Ctrl+C`, `Ctrl+Tab`) or the **leader** chord, `Ctrl+G`, followed by vim-style keys (`Ctrl+G e`, `Ctrl+G j`). The leader is `Ctrl+G` on Linux and on macOS alike: `Ctrl+Space`, the other usual choice, is taken by macOS to switch the input source, and `Alt`/`Option` composes characters on a Mac, so no builtin shortcut uses Alt; the few that follow the platform (`Ctrl+Q`/`Cmd+Q`) are written `<P-…>` in the keymap ([plugins.md](plugins.md#appkeymapsetkeys-action-opts)). `app.opt.leader` changes the leader of every `<leader>` mapping, the builtin ones included ([configuration.md](configuration.md#keymaptoml-and-the-leader)). They work in the prompt, the timeline, the tree and the chats sidebar. While a picker, a dialog, a form or the help has the focus, its own keys win: there `Ctrl+C` copies the text selected in the picker's field (with text selected in the `/login` key field it does nothing, as the key is never copied) and otherwise interrupts, the quit and full-screen keys still work, and only some chords reach the keymap (`Ctrl+Tab` leaves a waiting form, `Ctrl+G ff` closes the file picker it opened). While crest waits for the next key of a sequence, a **which-key** popup above the prompt lists the keys that can follow, with what each one does (`+2 more` when longer mappings start there, as `f` before `ff` and `fg`), and the line under the prompt shows what you have typed so far. The next key, `Esc` or a pause closes it: after `timeoutlen` (1 s by default) an exact mapping runs if there is one, otherwise the keys are dropped.

### Focus

The prompt has the focus at start and gets it back by itself after a picker, a menu, a dialog or a modal closes.

- `Ctrl+Tab` (or `Ctrl+G w`) moves the focus prompt → timeline → tree (when shown) → chats sidebar (the list, or the Crest mark while the sidebar is hidden; the strip is skipped) → prompt. The focused panel has an accent edge.
- `Esc` goes back to the prompt from anywhere. In the timeline it first closes what is open there: the questions menu, the "Copy" hint, or the state of the focused block (a zoom, a cursor, a selection, a measurement). An `Esc` the focused block does not need gives the focus back to the timeline, and the next one goes back to the prompt.
- `Ctrl+G Enter` (`block.focus_widget`) gives the keys to the widget of the selected block (the last one when none is selected), as a click on it would: a map, a drawing, a diagram, an image, a graph, a 3D model, a waveform, a timeline, a flame graph or a list. A block without keys of its own says so.
- Typing a letter while the timeline or the tree has the focus types it into the prompt and moves the focus there, except the vim keys of the timeline below and the keys of the focused block (`+`, `-`, `0`, `w`/`a`/`s`/`d`...).
- The rail of marks at the right of the timeline has one mark per question you asked; the mark of the current question is longer and brighter, and resting the pointer on a mark shows the whole question. The current question follows you: scrolling the chat with the wheel or the scrollbar selects the block at the top (at the very bottom, the last one), and the rail and the menu follow. A click on a mark opens the menu of your questions, scrolled to the current one, and goes to that question: if it is already on screen it is only selected, otherwise the chat scrolls to put it at the top. With the menu open, `Up`/`Down` walk your questions (the same way) and `Esc` closes it, after which they move blocks again. A click on the rail again, on a question, on its `✕` or anywhere else closes it too.

| Panel | Keys while it has the focus |
| --- | --- |
| Timeline | `k` / `j` or `↑` / `↓` select blocks, `g` / `G` or `Home` / `End` the first and last, `o` or `Enter` expands or collapses, `t` switches the view, `y` copies the block, `PageUp` / `PageDown` scroll. |
| Tree | `↑` / `↓` move, `→` / `←` open and close directories, `Enter` on a file inserts `@path`. |
| Chats sidebar | `↑` / `↓` or `k` / `j` move (kept in view), `Home` / `End` the first and last row, `Enter` opens the chat or folds the project, `←` / `→` fold and unfold (`←` on a chat goes to its project), `F2` or `r` renames (a chat or a project), `m` opens the menu of the row, `Delete` asks to delete and `Enter` (or `y`) confirms, `Esc` cancels or goes back to the prompt. In a menu `↑` / `↓` (or `k` / `j`) move, `Enter` chooses, `→` opens a submenu, `←` goes back and `Esc` closes. On the Archived row `Enter` folds it, and on an entry `Enter` restores it and `Delete` asks to delete it. On the Crest mark of the hidden sidebar `Enter` or `Space` opens the full sidebar and `Esc` goes back to the prompt. |
| Block widget (after a click or `Ctrl+G Enter`) | `+` / `-` / `0` zoom and fit, `Ctrl`/`Cmd` + wheel zooms, drag or `Shift` + wheel pans, `Esc` clears what is selected, then gives the keys back to the timeline; a list moves with `↑` / `↓`, `Home` / `End`, `Enter`. Each widget's own keys are in [Widget keys](#widget-keys). |
| File and text pickers | `↑` / `↓`, `Enter` inserts the reference, `Esc` closes, `Alt+P` preview, `Alt+C` / `Alt+R` / `Alt+W` case, regex, whole word. |
| Help | See [Help](#help). |
| Plugin modal | `↑` / `↓`, `PageUp` / `PageDown`, `Home` / `End` scroll, `Esc` closes. |
| Approval dialog | `↑` / `↓` + `Enter`, or `y`, `s` (`a`), `p`, `e`, `n`; `Tab` / `Shift+Tab` adjust the pattern; `Esc` rejects; `PageUp` / `PageDown`, `Shift+↑` / `Shift+↓` scroll the preview. |
| Filterable list (logs, `app.ui.list`) | After a click on a row, or `↓` from its filter: `↑` / `↓`, `Home` / `End` move the selection (kept in view), `Enter` opens or closes the selected item's fields. |
| Simulation board | See [Simulation board](#simulation-board). |

The help's Keys section (`F1`, then `2`) lists these fixed keys too, panel by panel, under the keymap; its search finds them (`/help sidebar`).

#### Widget keys

A block widget has the keys once you click it or press `Ctrl+G Enter` on its block. `=` works as `+` everywhere. A plain wheel scrolls the chat; `Ctrl`/`Cmd` + wheel zooms around the pointer and a drag (or `Shift` + wheel) pans.

| Widget | Keys |
| --- | --- |
| Waveform (`show_waveform`) | `+` / `-` zoom, `0` fits, `←` / `→` pan, a click in the waves puts the cursor there, `Esc` clears the cursor. |
| Map (`show_map`) | `+` / `-` zoom, `0` fits, a click picks a feature, `Esc` clears the picked feature. |
| Drawing (`show_dxf`) | `+` / `-` zoom, `0` fits; the layer list toggles layers. |
| Graph | `+` / `-` zoom, `0` fits, arrows pan, a click on a node focuses its neighbourhood, `Esc` clears the focus. |
| Timeline chart (spans, Gantt) | `+` / `-` zoom, `0` fits, `←` / `→` pan in time, a click selects a bar, `Esc` clears the selection. |
| 3D model (`/open`, `show_step`) | `+` / `-` zoom, `0` fits, `i` isometric view, `u` swaps the up axis (Y or Z), `s` cycles the section plane (off → x → y → z), `f` flips the kept side, `[` / `]` move the plane, `m` turns measuring on or off (a click picks a point, two give the distance), `Esc` clears the measured points. Drag orbits; right, middle or `Shift` drag pans. |
| Diagram (mermaid) and image | `+` / `-` zoom, `0` resets. |
| Flame graph | A click zooms into a frame, `Esc` goes back to the root. |

When a widget has nothing left for `Esc` to clear, `Esc` gives the keys back to the timeline, and the next one goes back to the prompt.

### Default key bindings

`<leader>` is `Ctrl+G` by default. `app.opt.leader` moves every `<leader>` mapping, the builtin ones below included, and frees `Ctrl+G` (see [configuration.md](configuration.md#keymaptoml-and-the-leader)); the table shows the default leader.

| Key | Action | What it does |
| --- | --- | --- |
| `Enter` | `submit` | Sends the prompt (if not empty) or runs the `/` command. |
| `Shift+Enter` | `newline` | Inserts a new line. |
| `Esc` | `focus.input` | Back to the prompt (hides the palette when it is open). |
| `Ctrl+Tab`, `Ctrl+G w` | `focus.next` | Moves the focus to the next panel. |
| `Ctrl+G k` / `Ctrl+G j` | `block.prev` / `block.next` | Previous / next block. |
| `Ctrl+G gg` / `Ctrl+G G` | `block.first` / `block.last` | First / last block. |
| `Ctrl+G o` | `block.toggle` | Expands or collapses the block (ToolCall, Thinking, Shell). |
| `Ctrl+G t` | `block.toggle_view` | Alternate view of the block (see [Blocks](#blocks)). |
| `Ctrl+G y` | `block.yank` | Copies the block's content to the clipboard. |
| `Ctrl+G i` | `image.mode` | Switches [pasted images](#pasted-images) between **→ Model** and **Chat only**. |
| `Ctrl+G M` | `prompt.mode` | Cycles the [prompt mode](#prompt-mode-the--button): Chat, Research, Deep research. |
| `Ctrl+G ff` | `picker.files` | File picker (fzf). |
| `Ctrl+G fg` | `picker.grep` | Text search (rg). |
| `Ctrl+G e` | `panel.tree` | Shows or hides the workspace tree (shown, it takes the focus). |
| `Ctrl+G m` | `model.pick` | Puts `/model ` in the prompt, which opens the model popup (the same as `/model`). |
| `Ctrl+G p` | `permission.cycle` | Cycles `ask` → `auto-edit` → `plan`. |
| `Ctrl+G P` | `mode.pick` | Puts `/mode ` in the prompt, whose palette lists the permission modes. |
| `Ctrl+G A` | `permissions.open` | Opens the [permission rules](#permission-rules-permissions) (the same as `/permissions`). |
| `Ctrl+G S` | `mcp.open` | Opens the [MCP servers manager](#mcp-servers-mcp) (the same as `/mcp`). |
| `Ctrl+G T` | `theme.pick` | Puts `/theme ` in the prompt, which opens the theme popup. |
| `Ctrl+G W` | `project.switch` | Goes back to the project picker (the same as `/project`). |
| `Ctrl+G s` | `panel.chats` | Cycles the chats sidebar: full, strip, hidden, and full again. The window opens hidden. |
| `Ctrl+G c` | `chat.new` | Starts a new chat where the open one is: in its project, or with no project and no directory when it has neither. |
| `Ctrl+G n` / `Ctrl+G b` | `chat.next` / `chat.prev` | Opens the next (older) / previous (newer) chat of this project, wrapping around. |
| `Ctrl+G ,` | `chat.rename` | Opens the name field of the open chat in the sidebar. |
| `Ctrl+G x` | `chat.delete` | Asks to delete the open chat (`Enter` confirms, `Esc` cancels). |
| `Ctrl+G B` | `chat.branch` | Branches the open chat: a new chat in the same project that starts with a copy of this one's blocks, and opens it (see [Chat and project menus](#chat-and-project-menus)). |
| `Ctrl+G O` | `timeline.outline` | Opens or closes the menu of your questions in this chat. |
| `Ctrl+G Enter` | `block.focus_widget` | Gives the keys to the widget of the selected block; `Esc` gives them back. |
| `Ctrl+G Ctrl+C` | `turn.interrupt` | Interrupts the running turn or command (the prompt keeps its text). |
| `Ctrl+G u` | `queue.edit` | Takes the last queued prompt back into the prompt (also `Up` in an empty prompt). |
| `Ctrl+G h`, `F1` | `help.open` | Opens the [help](#help). |
| `Ctrl+C` | `input.cancel` | In the prompt, as in a terminal: copies the text selected in the prompt; else clears the prompt (`Up` brings the text back); else interrupts the running turn or command. So with text in the prompt, `Ctrl+C Ctrl+C` clears and interrupts. With the focus on the chat and text selected in it, it copies that text; without a selection it interrupts. Over a picker it copies the text selected in its field and otherwise interrupts (with text selected in the `/login` key field it does nothing). |
| `Ctrl+Shift+C`, `Ctrl+Insert` | `selection.copy` | Copies the selected text, from the prompt or else from the chat. Never interrupts. (On macOS, `Cmd+C`.) Selecting text with the mouse in the chat gives it the focus and shows a **Copy** hint next to the selection. |
| `Ctrl+Q` (`Cmd+Q` on macOS) | `app.quit` | Quits crest; while a turn runs the first press only warns and a second one within 3 s quits. |
| `F11` (`Ctrl+Cmd+F` on macOS) | `window.fullscreen` | Enters or leaves full screen. |

You can redefine, add or remove mappings with `app.keymap.set` and `app.keymap.del` in `init.lua` ([plugins.md](plugins.md#appkeymapsetkeys-action-opts)), or with `[[bind]]` and `[[unbind]]` in a `keymap.toml` ([configuration.md](configuration.md#keymaptoml-and-the-leader)). In the help's Keys section, `c` copies a snippet that remaps the selected key in both forms. A mapping must start with a chord or the leader: one that starts with a plain key (`j`, `?`) would steal typing, so it is ignored with a warning. crest also warns at startup about an unknown action, the same keys mapped twice in one file (or by two plugins), and a mapping that is the start of a longer one (it then waits for `timeoutlen` before it runs).

### `/` commands

| Command | What it does |
| --- | --- |
| `/q`, `/quit`, `/qa` | Quits crest. |
| `/help [section\|search]`, `/h` | Opens the [help](#help), on a section (`commands`, `keys`, `tools`, `plugins`, `mcp`, `models`, `cli`, `files`, or its number) or with that search already typed. |
| `/tour` | Replays the [welcome tour](#welcome-tour-tour). |
| `/theme` | Opens the theme popup: `Up`/`Down` preview each theme in the window, `Enter` saves it (in `preferences.json`), `Tab` completes, `Esc` goes back to the theme in use. `/theme <name>` (or `/theme set <name>`) saves one directly. A theme set in `init.lua` still wins when crest starts. |
| `/model` | Opens the model popup over the models your providers let you use. |
| `/model <alias\|role\|id>` | Model for the **next** turn. Accepts an alias (`opus`), a role name (`plan`, which uses that role's whole spec) or a full id. `/model clear` goes back to the default model. |
| `/model set <id>` | Saves `<id>` as your model for the default provider (as `Enter` in the popup) and reopens the session. |
| `/mode <ask\|auto-edit\|plan>` | Changes the permission mode. `/mode ` (with the space) lists the three in the palette. |
| `/permissions` | Lists the [permission rules](#permission-rules-permissions) of this session and project, to remove them or move a session rule to the project. |
| `/clear` | Starts a new session with an empty timeline. The previous one stays saved. Does not work while a turn is running. |
| `/modal close` | Closes the front [plugin modal](#plugin-modals). |
| `/project` | Goes back to the [project picker](#opening-a-project); this project closes once you choose another one, and `Esc` or **Back** returns to it. Not while a turn or command runs. |
| `/login [anthropic\|opencode]` | Asks for the API key of Anthropic or OpenCode (`Tab` switches) in a masked field on a card like the welcome tour's, checks it, stores it in crest's encrypted secrets file and restarts the agent (it also opens by itself when there is no key). `Enter` or **Save key** submits; `Esc`, **Cancel** or the `×` closes it, also while the key is being checked; a check with no answer in 30 s fails with a message. See [configuration.md](configuration.md#model-providers-and-api-keys). |
| `/logout [anthropic\|opencode]` | Deletes the API key of that account (of every account without an argument) from crest's secrets file and restarts the agent. **Log out** in the `+` menu of the prompt does the same for every account. |
| `/!<command> [args]`, `/! <command>` | Runs a [shell command](#shell-commands-) in the workspace. |
| `/open @<path>` | Shows a workspace file in a modal ([Opening files](#opening-files-open-path)). |
| `/agent [explore\|plan] <what to do>` | Sends a job to a background agent (also `& <what to do>`). You keep chatting while it works; its report reaches the chat when it ends. See [Background agents](#background-agents-agent-and-). |
| `/agents [stop <n>\|stop all]` | Lists the session's background agents, or stops one or all of them. |
| `/skills` | Opens the help on the skills and custom commands: each one's name, arguments, description and where it comes from. Run one with `/<name> [arguments]`; see [Skills](#skills-and-custom-commands-claudeskills-claudecommands). |
| `/init [focus]` | Asks the agent to survey the workspace and write (or improve) its `AGENTS.md`: build and test commands, architecture, conventions. Anything after `/init` is passed along (`/init the frontend only`). The file is written through `write_file`, so you approve it like any edit; see [Project instructions](#project-instructions-agentsmd-and-claudemd). |
| `/mcp` | Opens the [MCP servers manager](#mcp-servers-mcp): every server with its state, tools and log; add, edit, test, restart, log in, turn on or off or remove one, all live. In a terminal (`-p`) it prints the table instead. See [configuration.md](configuration.md#mcp-servers). |
| `/mcp add`, `/mcp <name>`, `/mcp tools <name>` | The manager on its add form, on that server, or on that server's Tools tab. |
| `/mcp test\|restart\|enable\|disable\|login\|logout\|trust\|remove <name>` | The manager does that to the server: connects once more and reports; reconnects it; turns it on or off (remembered for `mcp.json` servers); OAuth login or logout; approves a workspace server and starts it; asks before removing it from its `mcp.json`. |
| `/plugin list` | Lists the plugins that declare capabilities, with their file, their capabilities and whether they are `approved` or `pending`. |
| `/plugin trust <name>` | Approves the capabilities of plugin `<name>` and activates them immediately (see [Plugin capabilities and trust](#plugin-capabilities-and-trust)). |
| `/implement <spec>`, `/implement resume` | Starts or resumes the implementation workflow for a Spec ([workflows.md](workflows.md#implementation-workflow)). |
| `/research <problem>`, `/research resume [n]`, `/research retry`, `/research list`, `/research` | Starts, resumes, retries, lists or queries the research workflow ([workflows.md](workflows.md#research-workflow)). |
| `/research accept`, `/reopen <section> [reason]` | On the [discovery engine](workflows.md#research-on-the-discovery-engine): freeze an approved discovery and derive its Spec; reopen a section so it and the later ones are written again. |
| `/stage`, `/back <stage>`, `/skip`, `/retry`, `/abort` | Commands of the active flow (implementation, or else research). |
| `/simulate <spec>` | Simulates the solution of a Spec (its folder, its number or its path) and opens its board in a full-size modal ([workflows.md](workflows.md#simulating-a-solution)). The verdicts land in the timeline. |
| `/<name> <args>` | A command registered with `app.commands.register`. |
| `/<dotted.action>` | Runs a builtin action, for example `/picker.files` or `/panel.tree`. |

An unknown command shows `unknown command /x (use /help, /model, /theme, /mode, /permissions, /clear, /project, /login, /logout, /picker.files, /picker.grep, /modal, /q; /help lists every command)`. `/mcp` is a controller command, so it is not in that list.

### Shell commands (`/!`)

`/!git status`, `/!cargo test -p ui` or `/! ls -la | head` runs the line with `sh -c` in the workspace (pipes, globs and variables work), without an approval: you typed it. It is cut after 120 s and `Ctrl+C` stops it.

A **Shell** block shows the command, its exit status (`exit 0` in green, otherwise red) and its output, stderr in red; output longer than 20 lines is collapsed (`Ctrl+G o`, or `o`/`Enter` with the timeline focused, expands it). The output also goes to the model with your **next** prompt, tagged as `<bash-input>`, `<bash-stdout>` and `<bash-stderr>` (each stream cut to 20 kB), so you can run a command and then ask about it.

### Help

`F1`, `Ctrl+G h` or `/help` open the help: a modal at 90 % of the window with everything you can use in this session, taken from what is actually loaded (not from this page).

| # | Section | What it lists |
| --- | --- | --- |
| 1 | Commands | The builtin `/` commands with their usage, then the commands of your plugins (with the plugin and its `desc`). |
| 2 | Keys | The effective keymap: the defaults plus your `app.keymap.set` and `keymap.toml` mappings (minus the removed ones), with the leader resolved, the action, its description, its source (`default`, `global`, `workspace`, `global keymap.toml`, `workspace keymap.toml` or `plugin <name>`) and `overrides default` where a mapping replaced a builtin one; then the fixed keys of each panel, tagged with the panel and `fixed`. |
| 3 | Tools | Every tool the agent has, grouped Built-in / Plugin / MCP, with its description, its effect (`read`, `write`, `execute`, `network`; `depends on input` for `run_command`) and its input schema (`Enter` expands it). |
| 4 | Plugins | Each loaded plugin or config file: its file, layer (`global` or `workspace`), what it adds (tools, commands, keymaps, hooks), its capabilities and trust state (`approved`, `pending` with the `/plugin trust` command, or `no capabilities`) and its load problems. |
| 5 | MCP servers | Name, transport, origin and state: `ready (N tools)`, `failed: …`, `starting`, `needs login` (with `/mcp login`), `disabled` (with `/mcp enable`), or held back because the workspace config is not trusted (with the `/mcp trust` command). The [manager](#mcp-servers-mcp) shows the same, live. |
| 6 | Models | Each role and the model it resolves to, the aliases, the `--model` override, the model of the next turn, the permission mode and the keys of `/permissions`. |
| 7 | CLI | The flags of `crest`, generated from the command-line parser. |
| 8 | Files & config | The workspace, the config files, the `AGENTS.md` and `CLAUDE.md` files the agent follows (with their imports), the plugins directory, the session database, the trust stores and the startup problems. |

| Key | Effect |
| --- | --- |
| `1`–`8`, `Tab` / `Shift+Tab`, click | Switches section. |
| `j` / `k`, arrows, `PageUp` / `PageDown`, `Home` / `End` | Moves the selection. |
| `Shift+↑` / `Shift+↓`, `Ctrl+D` / `Ctrl+U` | Scrolls without moving the selection (to read a tall expanded row). |
| `Enter` | Expands the selected row (a tool's input schema, a key's remap snippet). |
| `y` | Copies the selected row's command or name (`/plugin trust jira` for a pending plugin). |
| `c` | In Keys: copies a snippet that remaps the selected key, `app.keymap.set("<leader>ff", "picker.files")` for `init.lua` and the `[[bind]]` entry for `keymap.toml` (a Lua function's key gets `app.keymap.del` and `[[unbind]]`); edit it and paste it in one of the two files. A fixed key of a panel has none. |
| `/` | Goes to the search box: what you type filters every section at once (each word must appear in the row, ignoring case; in Keys that is the keys, the action, the description, the source or the panel: `/help keymap.toml` lists what the `keymap.toml` files map). The arrows still move; `Enter` goes back to the list. |
| `Esc`, `✕` | Closes the help; the focus goes back where it was. |

### File references with `@`

When you pick a file in the tree, in a picker or in a `Sources` block, `@path ` (or `@path:line ` for a grep result) is inserted at the prompt cursor, and the prompt gets the focus. It is plain prompt text: the model reads it as a reference and opens the file with its tools.

You can also type it. While the last word of the prompt starts with `@`, a popup lists the entries of the directory it names, relative to the workspace root (the directory crest was started in, or `--workspace`): `@` lists the root, `@src/` lists `src/`, `@src/co` the entries of `src/` that match `co`. Directories come first, marked `▸` and ending in `/`. `↑`/`↓` choose, `Tab` completes (a directory as `@src/components/`, whose entries are listed next; a file as `@src/main.rs `), `Enter` completes the chosen entry or, once the word already is it, sends the line, and `Esc` hides the popup. Gitignored and sensitive files (`.env*`, `*.pem`...) are not suggested, and a path that leaves the root (`@../`, `@/etc/`) gets no suggestions.

A path with spaces is quoted: `@"My Docs/notes v2.md"`. Completion switches to that form by itself when an entry has a space (`@My` → `@"My Docs/`), keeps the quote open while you go down directories and closes it after a file (`@"My Docs/notes v2.md" `). The tree, the pickers and `Sources` quote the paths they insert the same way, and `/open` accepts the form, closed or not.

### Opening files (`/open @path`)

`/open @src/main.rs` shows the file in a modal (`Esc` closes it). The `@` is not part of the path, which is resolved from the workspace root whatever the directory of a command or subprocess. The viewer depends on the extension: Markdown is rendered, JSON is a collapsible tree (or source when it does not parse), `.mmd`/`.mermaid` a diagram, `.diff`/`.patch` a colored diff, png/jpeg/gif/webp/svg/bmp/ico a picture with zoom and pan, `.obj`/`.stl`/`.ply` a 3D model, and anything else highlighted source, HTML and CSV included. The file is only shown, never run or rendered as a page.

A 3D model (OBJ, ASCII or binary STL, ASCII or binary PLY) opens in a viewer with an orbit camera, fitted to the model. Drag orbits; right-drag, middle-drag or `Shift`+drag pans; `Ctrl`/`Cmd` + wheel zooms (a plain wheel keeps scrolling the chat, as over maps and DXF drawings, which zoom the same way). With the viewer focused (click it), `+`/`-` zoom, `0` fits the model again, `i` switches to the isometric view and `u` swaps the up axis (STL and PLY start with Z up, OBJ with Y up); the buttons in the corner do the same. Only the geometry is shown, flat shaded: materials, textures and colours are ignored. The line under the viewer gives the vertices, triangles and size in the file's units. Without a GPU (or with `CREST_RENDER3D=off`) the model is drawn with 2D paths, at most 20 000 triangles of it.

It follows the file tools' rules: a path outside the workspace (`..`, an absolute path elsewhere, a symlink pointing out) or matching the sensitive-path patterns is refused, and so are directories, binaries that are not pictures or models and files over 2 MiB (64 MiB and a million triangles for a model). Files longer than 20 000 lines are cut, and the title says so. The status bar says why a file did not open.

### Prompt mode (the `+` button)

A round `+` button at the start of the prompt opens a menu above it with the **mode** of the prompt (Chat, Research, Deep research, each with what it does), two **inserts**: `@` (a workspace file) and `/` (a command), which type that character and open its completion, and under **Manage** the [MCP servers](#mcp-servers-mcp) manager, the same as `/mcp`, and **Log out**, the same as `/logout`: it deletes the stored API keys of every account, without asking, and the key dialog opens. In the menu `Up`/`Down` choose, `Enter` picks and `Esc` closes it; any other key closes it and is typed.

While the mode is not Chat a chip with its name and a `×` sits next to the button, and the empty prompt asks for a problem (`Describe the problem to research…`). Enter then sends `/research <text>` in Research and `/research --deep <text>` in Deep research, the same lines you can type; a line that starts with `/` or `!` is sent as typed, never wrapped. The history keeps what you typed. The mode stays until you change it back: the chip's `×`, `Backspace` in an empty prompt, or Chat in the menu return to Chat, and `Ctrl+G M` (`prompt.mode`) cycles Chat, Research, Deep research without the mouse. The button and the chip together are at most 160 px wide.

### Pasted images

Pasting an image (`Ctrl+V` with a screenshot or a copied picture) puts it in a tray above the prompt, with a thumbnail, its size in pixels and bytes, and a `×` to remove it. The text already typed stays, and you can paste several (up to 20). `Backspace` in an empty prompt removes the last one.

A chip in the tray says what `Enter` does with the images, and the line under it repeats it:

- **→ Model** (the default): the images go to the model with the prompt, in the same message after the text, and appear in the timeline under your prompt. If the model of the turn does not take images, nothing is sent and an error says so; an active research or implementation flow does not take them either.
- **Chat only**: the images (and the text, if any) are added to the timeline as Image blocks and saved with the session; the model is **not** called, and the images are not sent with later prompts.

A click on the chip or `Ctrl+G i` (the keys of `image.mode`; the hint under the tray names the ones in use) switches it; it goes back to **→ Model** after each send. A `/` command leaves the images in the tray.

Images go out as png, jpeg, gif or webp: bmp, tiff, ico and pnm are converted to png first, and svg is refused. An image larger than 8000 px on a side or 5 MB is refused with its size. Images are kept in memory until sent (nothing is written to disk); sent ones are stored in the session database with the conversation. Clicking an Image block in the timeline opens it in a modal with zoom and pan.

On Wayland, a copy that offers both text and an image may paste as text (GPUI reads the text first); screenshots paste as images. Copied files (from a file manager) are not attached.

### Pickers (`Ctrl+G ff`, `Ctrl+G fg`)

Open them with `Ctrl+G ff` (find a file) and `Ctrl+G fg` (search text), or from the `/` palette as `/picker.files` and `/picker.grep`; the prompt's placeholder recalls the keys. They use the same ports as the agent's `find_file` and `grep` tools, so you see what the model would see:

- they respect `.gitignore`;
- they exclude `.git/`;
- they apply the sensitive paths.

Results update as you type, with a 120 ms debounce. While a search runs the field shows a spinner and the previous results stay, dimmed. The line under the results gives the count, `100 of 2345 (truncated)` when the search returned only part of the matches. Long paths are cut from the left (`…/src/main.rs`).

With an empty query, `Ctrl+G ff` lists the files you chose last (marked `recent`), then the first files of the workspace.

`Ctrl+G fg` searches for the literal text, ignoring case, by default. The chips under the field, or their keys, change that: **Match case** (`Alt+C`), **Regex** (`Alt+R`, ripgrep syntax) and **Whole word** (`Alt+W`). The options stay as you left them for the next search. The match is highlighted in each row.

On a window at least 860 px wide the popup has two columns: the results and a preview of the highlighted one, with line numbers and syntax colors. For a text match it starts 10 lines above the match, whose line and text are marked; it shows the lines grep returned at once and the file a moment later. Pictures (png, jpeg, gif, webp, svg, bmp, ico) and 3D models (obj, stl, ply up to 8 MB) are previewed as a still, the same files `/open` shows in a viewer; other binary files, and STEP parts, get a card that says so (`Enter` inserts the path, `/open @path` shows the file). `Alt+P` hides or shows the preview.

| Key | Action |
| --- | --- |
| `↑` / `↓`, `Ctrl+P` / `Ctrl+N` | Move the selection; the list scrolls to keep it in view. |
| `Enter` | Insert the `@...` reference into the prompt. |
| `Esc` | Close, even when the focus left the search field. |
| `Alt+P` | Hide or show the preview. |
| `Alt+C` / `Alt+R` / `Alt+W` | In `Ctrl+G fg`: match case, regex, whole word. |
| `Ctrl+G ff` / `Ctrl+G fg` | Close the picker open in that mode, or switch to the other one. |

A click outside the popup or on its `✕` closes it too. The footer lists these keys.

### Workspace tree (`Ctrl+G e`)

A 280 px side panel, hidden at startup; shown, it takes the focus (`↑`/`↓` move, `→`/`←` open and close directories, `Enter` on a file inserts `@path`, typing or `Esc` goes back to the prompt). It comes from the same `tree` the agent uses: it shows up to 16 levels and leaves out ignored files and `.git/`. In a project with several directories each directory is a top-level folder named after it.

- Clicking a directory opens or closes it.
- Clicking a file inserts `@path`.
- The tree refreshes by itself when files change (it watches the directory, with a 200 ms debounce), keeping the selected file selected (when it is gone, the row that took its place). If the watcher cannot start, the notice `the tree will not refresh by itself: …` appears.
- Until the first listing arrives it says `Loading the files…`; a workspace with nothing to list says so.

### Model popup (`Ctrl+G m`, `/model`)

`Ctrl+G m` and `/model` put `/model ` in the prompt. While the line is `/model ` (or `/model set `) followed by a word, a popup above the prompt lists, like the `@` one, the models that the providers with a key offer **and your account can use** (`GET /v1/models`, listed once per session, with their prefix: `opencode-zen:glm-5.3`), plus the aliases whose model is among them. The word filters them: ids or aliases that start with it (also after the prefix) come first, then those that contain it. `●` marks the model of the next turn.

| Key | Action |
| --- | --- |
| `↓` / `↑` | Move the selection. |
| typing | Filter by alias or id. |
| `Enter` | Save the model as yours for the default provider (`/model set <id>`); the session reopens (and resumes) so every role and workflow uses it. |
| `Tab` | Complete the line to `/model set <id>`. |
| `Esc` | Hide the popup; `Enter` then sends the line as typed (`/model opus`: the next turn only). |

The popup opens by itself when the default provider has no model yet (OpenCode right after `/login opencode`). See [Model providers](configuration.md#model-providers-and-api-keys).

### Approvals and permission modes

Each tool declares its effect (`read`, `write`, `execute` or `network`), and the permission mode decides what happens:

| Mode | Read | Edit files | Run commands / network |
| --- | --- | --- | --- |
| `ask` (default) | yes | asks | asks |
| `auto-edit` | yes | yes | asks |
| `plan` | yes | no (denied) | no (denied) |

To change mode: `Ctrl+G p`, `/mode <mode>`, `m` in [`/permissions`](#permission-rules-permissions) or `--mode` at startup.

`run_command` counts as a read only for `git log`, `git blame`, `git diff`, `git status` and `git show` without options that write (`--output`, `--no-index`, `--contents`, `--ext-diff`). Any other command counts as execution.

When approval is needed, a dialog opens with the colored diff (for edits) or with the exact command and its directory (for `run_command`), and under it the answers as rows: `y`, `s`, `p`, `e` (edits only) and `n`.

```
 › y  Yes, once
   s  Yes, this session for   ‹ cargo test * ›
   p  Yes, always in project  ‹ cargo test * ›
   n  No, tell crest why…
```

| Key | Answer |
| --- | --- |
| `↑` / `↓`, `Enter` | Move the cursor through the rows and pick the one under it. A click on a row picks it too. |
| `y` | Approve this once. |
| `s` (or `a`) | Approve and allow the pattern in the chip for the rest of the session. |
| `p` | Approve and allow the pattern in this workspace for good: it is written to `.crest/permissions.local.toml`. |
| `e` | Only for edits (`edit_file`, `write_file`): approve and switch the session to `auto-edit`, so the next edits are not asked (`Ctrl+G p` or `/mode ask` undoes it; the row names the key of `permission.cycle` in your keymap). This is "allow all edits": no rule is stored and the mode is not saved, so the next run starts in `ask` again. Sensitive paths and files outside the workspace are still refused. |
| `Tab` / `Shift+Tab` | Widen or narrow the pattern of the `s` and `p` rows (see [Patterns](#patterns)). The `‹` `›` arrows of the chip do the same with the mouse. A broader pattern shows what it allows (``allows any `cargo test …` ``). |
| `n` | Reject. It first asks for an optional reason, which is passed to the model: type it and press `Enter`, or `Esc` to go back. |
| `Esc` | Reject without a reason (the dialog's footer reminds you). |
| `PageUp` / `PageDown`, `Shift+↑` / `Shift+↓`, `Home` / `End` | Scroll a long preview. |

If several requests arrive, they wait in a queue. A denied tool (by you, by the mode or by a hook) is not retried automatically: the model gets the reason and decides.

#### Patterns

The `s` and `p` rows allow a pattern, not only the call they answer. Tab widens it along a ladder; the middle rung is proposed first when there is one:

| Tool | Ladder (narrowest first) |
| --- | --- |
| `run_command` | The exact command (`run_command(cargo test -p ui)`), the program and its subcommand (`run_command(cargo test *)`, proposed), the whole program (`run_command(cargo *)`). The subcommand is the first argument that does not start with `-`, so `ls -la` only offers the exact command and `ls *`. |
| `edit_file`, `write_file` | The exact file (`edit_file(src/ui/view.rs)`), its folder (`edit_file(src/ui/*)`, proposed), the folder above (`edit_file(src/*)`). |
| MCP and plugin tools | The exact input, or any input of that tool (`mcp__jira__search`, written without parentheses). |

A command pattern compares the command's arguments one by one, not its text: `cargo test *` allows `cargo test -p ui` but not `cargo testx`, and `ls *` does not allow `lsof`. A path pattern stops at folder boundaries (`src/ui/*` does not allow `src/uikit/a.rs`).

Some programs only get the **exact** command, because what they run is in their arguments; the chip shows the exact command and says why:

- shells: `sh`, `bash`, `zsh`, `fish`, `dash`, `ksh`, `csh`, `tcsh`, `nu`, `pwsh`, `powershell`, `cmd`;
- wrappers that run another command: `env`, `sudo`, `doas`, `xargs`, `nohup`, `time`, `nice`, `timeout`, `stdbuf`, `ionice`;
- package runners: `npx`, `bunx`;
- interpreters and runners given inline code or a package: `python… -c`, `node -e`/`--eval`/`-p`/`--print`, `perl -e`/`-E`, `ruby -e`, `php -r`, `lua -e`, `deno eval`, `bun -e`/`--eval`/`x`, `npm exec`, `pnpm dlx`/`exec`, `yarn dlx`.

The program is compared by its base name, ignoring case and `.exe` (`/usr/bin/bash`, `python3.12`). The lists are `EXACT_ONLY_PROGRAMS` and `EXACT_ONLY_WHEN` in `crates/domain/src/permission.rs`.

There is deliberately no "allow every command" answer, unlike "allow all edits" (`e`): a broad command rule (`bash *`, `npx *`, even `find *`) grants far more than it seems, so commands are allowed one pattern at a time.

#### Session and project rules

- **Session** (`s`): the rule lasts for this session. It is saved with the session and comes back when the session is resumed; `--new` and headless without `--continue` start without session rules, while `/clear` keeps those of the current run.
- **Project** (`p`): the rule is written to `<workspace>/.crest/permissions.local.toml` and applies to every session in this workspace, now and later. The file is plain TOML ([configuration.md](configuration.md#project-permission-rules-permissionslocaltoml)) and can be edited by hand, also to add **deny** rules, which win over everything else: over allow rules, over `auto-edit` and over reads.

crest only reads the `.local` file, never a shared `permissions.toml`: a cloned repository must not be able to grant itself permissions. Keep it out of version control; add this to your `.gitignore`:

```gitignore
.crest/*.local.toml
```

If crest cannot save a project rule (the file is not writable, or it has entries crest cannot read), the rule still applies to this session and a warning says why.

#### Permission rules (`/permissions`)

`/permissions` or `Ctrl+G A` opens a modal with the rules in force, grouped as **Session**, **Project** (with the path of the project file) and **Deny**, each row in the notation above with its scope. The current permission mode is shown on top with the key that cycles it. Changes apply at once: the next approval already sees them.

| Key | Effect |
| --- | --- |
| `↑` / `↓`, `k` / `j`, `PageUp` / `PageDown`, `Home` / `End`, click | Selects a rule (it stays in view). |
| `d`, `Delete` | Removes the selected rule. A project rule asks first: `y`, `d` or `Enter` confirm and any other key keeps it; it is then removed from the file too. |
| `p` | Moves the selected session rule to the project file. |
| `m` | Cycles the permission mode, like `Ctrl+G p`. |
| `/` | Goes to the filter box: typing filters by the rule, its group or its scope. `Enter` or `↓` go back to the list. |
| `Esc` | Closes the modal. |

With no rules it says so (`No rules yet — answer s or p in an approval to add one`). If the project file has entries crest cannot read, the modal lists them and explains that crest will not rewrite the file until they are fixed: removing or promoting a project rule then fails with that reason, and the rules it could read still apply.

The same dialog appears when the session reaches its spending cap (`app.opt.max_session_cost`). See [configuration.md](configuration.md#cost-and-spending-cap).

#### MCP servers (`/mcp`)

`/mcp`, `Ctrl+G S`, the **MCP servers** row of the prompt's `+` menu or the dock at the bottom of the full chats sidebar open the manager: on the left the servers under **Global** (`~/.config/crest`) and **This workspace** (`<workspace>/.crest`), each with a dot for its state and its tool count; on the right the chosen one with its state (`ready · 8 tools`, `starting`, `needs login`, `untrusted`, `failed`, `disabled`), its transport and layer, an **Enabled** switch, a banner when it needs you (a **Log in** button, **Trust and start** with the command it would run, the error and the last lines of stderr with **Retry**), the actions **Test**, **Restart**, **Log in again** / **Log out**, **Edit** and **Delete**, and three tabs: **Overview** (command and environment or URL and headers, secrets masked with a `show` link; effect, timeouts, the `mcp__<name>__<tool>` prefix and the file it is saved in), **Tools** (each one unfolds its arguments) and **Log** (what happened to it: connected, restarted, logged in, failed...). Everything applies live: nothing needs a restart.

Servers declared in `init.lua` are listed read-only (an `init.lua` chip): edit them there. **Add server** (or `a`) and **Edit** open a form with the same fields `app.mcp.add` takes: name, local command (with arguments, environment and working directory) or remote URL (with headers and an optional OAuth client), where to save it (**Every project** writes `~/.config/crest/mcp.json`, **This workspace** writes `<workspace>/.crest/mcp.json` and approves it at once), the effect of its tools and its timeouts. **Test connection** connects it without saving; **Add and start** / **Save and restart** write the file and start it. A workspace `mcp.json` server that was not saved from the manager waits for `/mcp trust` like one from `.crest/init.lua`. See [configuration.md](configuration.md#mcpjson).

| Key | Effect |
| --- | --- |
| `↑` / `↓`, `k` / `j`, `PageUp` / `PageDown`, `Home` / `End`, click | Chooses a server. |
| `Tab` / `Shift+Tab` | Overview, Tools, Log. |
| `a`, `e`, `d` | Adds a server; edits or deletes the chosen one (`d` asks first: `Enter` or `y` deletes, any other key keeps it). |
| `t`, `r`, `l` | Tests the chosen server, restarts it, logs in (any http server: with the client of its `oauth` block, or by registering crest on its own). |
| `Space` | Turns the chosen server on or off (remembered in its `mcp.json`; for an `init.lua` server, until crest closes). |
| `/`, `f`, `o` | Goes to the server filter; to the tools filter; unfolds a tool. `Enter` or `Esc` go back to the list. |
| `Tab`, `Ctrl+Enter`, `Esc` (in the form) | Next field (`Shift+Tab` the previous); save and start; leave the form (the manager stays). |
| `Esc` | Closes the manager. |

### Blocks

| Block | Source | Interaction |
| --- | --- | --- |
| Text | Model reply (streamed markdown); your prompt appears quoted with `>`. | — |
| Thinking | Extended thinking. | Collapsed to one line; `Enter` expands it. |
| ToolCall | Any tool: one line with name, subject and status (pending, awaiting approval, running, ok, failed, denied, cancelled). | `Enter` shows the input and the output. |
| Shell | `/!command` | `$ command`, exit status and output; long output collapsed until `Enter`. ANSI colours and bold/dim/italic/underline are drawn, the 16 basic colours from the theme's `ansi.*` tokens. |
| Diff | `edit_file`, `write_file` | Colored diff with its approval status. |
| Chart | `show_chart` tool (bar, line, area, pie). | **`t` toggles a table** of the same data. Hovering a bar shows its value; on lines and areas a crosshair shows every series at that point. Many categories or long labels switch bars to horizontal. |
| Table | `show_table` tool | Fills the block's width; long cells wrap (up to 8 lines) and numbers stay on one line, right-aligned. Shows 12 rows until **Show all N rows** (at most 500 drawn; `y` copies all). Clicking a header cycles descending → ascending → original, over every row. |
| Mermaid | `show_mermaid` tool | Dragging pans the diagram; `Ctrl`/`Cmd` + wheel zooms; with the diagram focused (click), `+`/`-` zoom and `0` resets. `t` shows the source. If it does not parse, the source and the error are shown. |
| Markdown | `show_markdown` tool | Document typography; `t` shows the source. |
| Custom | Lua plugin tools | See [plugins.md](plugins.md#appui-custom-blocks). |
| Sources, StageHeader | Research workflow | In Sources, clicking (or `Enter` on) a file inserts `@path:line`, and on a URL opens the browser. |
| Image | [Pasted images](#pasted-images), research workflow, `show_wavedrom` | Kept at its aspect ratio, at most 360 px high; a click opens it in a modal with zoom and pan. SVG is rasterized off the UI thread at the window's scale (sharper when zoomed). |
| Computed | `stats_*`, `calc`, `convert`, `solve_lp`, `solve_equations`, `monte_carlo`, `cash_flow`, `decision_matrix`, `app.compute.*` | A card of engine numbers; see [Statistics and calculations](#statistics-and-calculations). |
| Form | `ask_user` | Typed questions the turn waits on; see [Forms](#forms-ask_user). |
| Plot | `show_plot`, `app.ui.plot` | Functions and xy data on linear or log axes, a slider per parameter; hovering shows a crosshair with the values and a dot per layer. |
| Test report | `show_test_report` | Totals by outcome, failures first; a click on a chip filters, on a case shows its trace, on its location opens the file. |
| Findings | `show_findings` | SARIF results by file and severity; chips filter, the line opens the file there, `docs` opens the rule's page, a suggested fix shows as a diff. |
| Dataset | `show_dataset`, `app.formats.dataset` | Shape, a profile row per column (type, missing share, distinct, min, max, sparkline) and the first rows as a sortable table. |
| Molecule | `show_molecule`, `app.formats.molecule` | 2D structure tinted to the theme and a strip with formula, MW, charge and canonical SMILES; a chip compares the model's formula. |
| Plate | `show_plate`, `app.ui.plate` | A 96- or 384-well heatmap with a sequential, diverging or log scale and a legend; each well has a tooltip with its name, label and value. |
| Trace | `show_trace`, `app.formats.trace` | A distributed trace as a waterfall: one row per span under its parent, coloured by service, failed spans in red, events as ticks; `Ctrl`/`Cmd` + wheel zooms, dragging pans, hovering shows the attributes and `critical path` keeps only the spans on it. |
| Flame graph | `show_flamegraph`, `app.formats.flamegraph` | A profile as an icicle (callers above callees), widths by value; a click zooms into a frame, `reset` or Escape goes back, the search box highlights matching frames with their share, and a table lists the functions with the most self time. |
| Logs | `show_logs`, `app.formats.logs` | A log file as a filterable list with level colours, a histogram of lines over time, chips by level and by fields such as the service, a text or `/regex/` filter, follow mode; a row opens to its fields and stack trace. |
| Error | API, tool or config failures | Message and suggested action. |

In the table, `Enter` means `Ctrl+G o` from the prompt or `o`/`Enter` with the timeline focused, and `t` means `Ctrl+G t` from the prompt or `t` with the timeline focused. `t` only has an effect on Chart, Markdown and Mermaid. `Ctrl+G y` (or `y` with the timeline focused) copies the content of the selected block.

**Copy as.** The selected block shows a `copy as` row under it with the other forms it can be copied in: TSV and CSV for tables and charts (a chart as its data table), the JSON of a plot, the Mermaid source, the failing tests of a report, the `file:line` list of findings, the plain output of a Shell block (without colours), the profile and preview CSV of a dataset, the SMILES, canonical SMILES, formula and SVG of a molecule, a plate as CSV, the spans CSV and critical path of a trace, the folded stacks and self-time CSV of a flame graph, the lines of a log, and for a computed card the APA line, its reproduce lines (Lua, Python, R, shell) and the envelope JSON.

### Statistics and calculations

The model is told never to compute numbers in its head: it calls an engine, and the engine's numbers are the only ones the card shows.

| Tool | What the engine does |
| --- | --- |
| `stats_describe` | n, missing, mean, SD, median, quartiles, min/max, skew and kurtosis per variable (and per group with `by`); counts and percentages for categorical columns. |
| `stats_test` | Welch, Student, paired and one-sample t, Mann-Whitney, Wilcoxon, χ² and Fisher 2×2; `auto` chooses from Shapiro-Wilk and Brown-Forsythe checks. Effect sizes (Cohen's d, Hedges g with CIs, rank-biserial r, Cramér's V, odds ratio). From the third test of a session every card carries a `multiple_comparisons` warning with the count, suggesting Holm or a pre-registered plan. |
| `stats_regress` | OLS with coefficients, SE, t, p, CI, standardized β and VIF; R², adjusted R², F, AIC/BIC; Durbin-Watson, Jarque-Bera, Breusch-Pagan, the largest Cook's distance and the condition number as diagnostics. |
| `stats_correlate` | Pearson, Spearman or Kendall matrix with Holm (default), BH or Bonferroni adjustment. |
| `calc` | A sheet of named lines (`v = 100 km/h`, `t = 90 min`, `d = v * t -> km`) evaluated in order by numbat; each line shows its value, unit and dimension, and a unit error appears on its line. |
| `convert` | A unit conversion with the factor, whether it is exact, the dimension and an optional uncertainty. |
| `stats_distribution` | One numeric variable (per group with `by`): histogram with the binning rule and width stated (Freedman-Diaconis by default, Sturges, Scott or fixed), Gaussian density with its bandwidth rule (Silverman, Scott or fixed), box and violin with 1.5×IQR outliers, normal QQ with a pointwise band, ECDF with its DKW band. |
| `stats_contingency` | Two categorical columns (`row`, `column`) or the counts in `table`: observed and expected counts, row and column percentages, adjusted standardised residuals as a heatmap, Pearson's χ² or, with `test: auto`, Fisher's exact test when an expected count is below 5 (any r×c; simulated with a seed when too large to enumerate), Cramér's V and the odds ratio with its interval on 2×2 tables. |
| `stats_power` | Power and sample size for two-sample, one-sample and paired t, one-way ANOVA and two proportions (R's `pwr` formulas on noncentral t and F); solves for whichever of `n`, `power`, `effect` or `alpha` is missing and draws the power curve. |
| `stats_ab_test` | Visitors and conversions per arm: each rate with its interval, absolute and relative lift with intervals, a z test (Fisher when counts are small), achieved power, a sample-ratio-mismatch χ² against `expected_split`, and a peeking warning from `looks` and `planned_visitors`. |
| `stats_bootstrap` | A seeded bootstrap of the mean, median, SD, trimmed mean or a difference between two groups: B resamples (2000 by default), percentile, BCa, basic and normal intervals, the Monte Carlo SE and a histogram with the observed statistic. The seed is in the card, so Recompute reproduces it. |
| `stats_forecast` | MSTL decomposition (trend, one panel per season in `periods`, remainder) and an AutoETS forecast of `horizon` steps with 80 and 95 % bands; with `holdout` the last points are kept back and MAPE/sMAPE reported. Warns when the horizon goes far beyond the training range. |
| `solve_lp` | A linear or mixed-integer program (`objective` and `constraints` in calculator notation over `variables` with bounds, `integer` or `binary` flags): status, objective, each variable with its reduced cost, each constraint with slack, whether it binds and its dual, and a sentence per binding constraint ("one more hour of `labor` is worth 12.50"). |
| `solve_equations` | One equation or a small square system (`lhs = rhs` in calculator notation) by a bracket scan over `range` or damped Newton from the `guess` of each unknown: the solution, ‖F(x)‖ and per-equation residuals, iterations, tolerance and a plug-back row per equation. |
| `monte_carlo` | A seeded simulation of `model` over `inputs` with named distributions (fixed, uniform, normal, lognormal, triangular): P5/P50/P95, mean with its MCSE, a histogram, a convergence trace and a tornado sorted by swing. Without `model` it is a Fermi estimate: the product of lognormal ranges, with a source per leaf. |
| `cash_flow` | Net `flows` per period at `rate`, in decimal arithmetic: NPV, every IRR (with a warning on several sign changes), MIRR from `finance_rate` and `reinvest_rate`, simple and discounted payback and the NPV-against-rate curve with the IRR crossings. |
| `decision_matrix` | `options` scored on weighted `criteria` (each a benefit or a cost, normalised min-max, by the maximum or not at all): weighted totals, rank, how far each weight can move before the first place changes, and a tie warning. |

The data is a CSV/TSV file of the workspace (`data.path`, read through the same guard as `read_file`) or inline columns where `null` is a missing value. Every card has the same parts:

- **Header**: the method and why it was chosen, and the **provenance chip** (engine, a short BLAKE3 hash of the input, the time). A click on the chip shows the inputs and the reproduce lines.
- **Assumptions**: a checklist of each check (pass, fail, not checked), open when one fails. A calc sheet shows its unit readings as chips on their lines instead.
- **Results**: numbers right-aligned in the monospace font. A regression adds residuals vs fitted and a normal QQ plot; a descriptive card a small histogram per variable.
- **Sentence and APA line**: a plain-language sentence and the APA line (italic symbols, `Copy`), both filled from the engine's values by templates, never written by the model.
- **Warnings** (small n, expected counts below 5, VIF above 10, unadjusted correlations...) and **alternatives** to the chosen method.
- **Footer**: `Engine output` toggles the raw envelope, **Recompute** runs the stored request again (re-reading the file), and buttons copy the reproduce line (Lua, Python, R, shell) and the envelope JSON.

After Recompute the header shows **✓ Verified · reproduced <time>** when every value matches, or **✗ Mismatch · N values changed** with a diff of the changed values. **Stale input** means Recompute found the data file changed since the card was computed (a warning names the old and new hashes). A failed recompute says why under the card.

**Number slots.** Each tool result lists the card's values as slots, and the model cites them in its reply as `⟦id.key⟧` (for example `⟦st_1a2b3c4d5e6f.p_value⟧`; the ASCII form `[[calc:id.key]]` also works). The timeline replaces each slot with the engine's value as the card displays it; a slot that names no known value stays as written. Any other number the model typed (outside slots, math, code, years, versions and the numbers in your prompt; whole numbers up to 10 are ignored) is counted in a chip under the reply, **⚠ N numbers not from an engine**; a click lists them.

### Math in text

TeX math in replies and markdown blocks is typeset with RaTeX: inline `$..$`, `\(..\)` and `\ce{..}` (mhchem) on the text baseline, and display `$$..$$`, `\[..\]` and ```` ```math ```` fences centered (scrolled sideways when wider than the column). A single `$` follows pandoc's rule, so prices such as `$5 and $20` stay prose; code spans and fences are left alone. A formula that does not parse shows as a monospace chip with the source, the error and **Copy LaTeX**. A calc sheet shows its lines' formulas the same way.

### Forms (`ask_user`)

When the model needs structured answers it calls `ask_user` with a JSON Schema object instead of asking in prose, and the turn waits for you. Each property becomes a field: one-line or multi-line text, a number or integer with bounds, a checkbox, radio buttons for one choice and checkboxes for several; `*` marks the required ones. The form takes the focus: `Tab` / `Shift+Tab` move between the inputs, `Enter` in a one-line field submits, `Esc` cancels (once you have typed or chosen something, the first `Esc` only asks and a second one discards the answers; the footer says so) and `Space` toggles a checkbox or a radio button. **Submit** checks every field and shows the problems inline; the answer goes to the model as JSON and the block keeps it read-only. A cancelled form says so and the model goes on without it. A form left from an interrupted turn or a resumed session shows "Not waiting for an answer". In headless mode the form is asked on the terminal ([Headless mode](#headless-mode)).

### Plots, reports, data, lab and operations blocks

- **`show_plot`**: explicit functions `f(x)`, parametric curves `x(t), y(t)` and implicit curves `f(x, y) = 0`, in calculator notation (`2x`, `a sin(x)`, `x^2`, `sqrt`, `ln`, `pi`...), plus scatter or line series of numeric points. Each parameter gets a slider; dragging it re-plots at once. `x_scale` / `y_scale` take `log` for an axis in decades (values at or below 0 are skipped with a note) and `aspect = "equal"` keeps one unit as long on both axes.
- **`show_test_report`**: a JUnit XML file (cargo nextest, pytest `--junitxml`, Surefire, Jest/Vitest, gotestsum; nested suites read as `outer / inner`) or a saved libtest / nextest JSON event stream (`cargo nextest run --message-format libtest-json`). Passed tests are folded into one row.
- **`show_findings`**: a SARIF 2.1.0 log (clippy-sarif, semgrep, CodeQL, ESLint), the most severe files first. A result's first suggested fix is shown as a unified diff when the tool can read the file it edits; otherwise its edits are listed.
- **`show_wavedrom`**: a WaveDrom timing diagram from WaveJSON, drawn as an SVG Image block tinted to the theme.
- **`show_dataset`**: CSV, TSV, JSON lines or Parquet. Text files are read up to 32 MiB (beyond that the profile covers the first rows and says `sampled`), Parquet files up to 256 MiB; Arrow IPC is not supported. The model is told to look at a file this way before running statistics on it.
- **`show_molecule`**: a structure from SMILES with values computed from it, never from the model. With `claimed_formula` a chip shows whether the model's formula matches; a SMILES that does not parse shows the error (and the model gets it too).
- **`show_plate`**: a 96- or 384-well plate map. `scale` is `sequential` (default), `diverging` around `center` (fold changes, z-scores; 0 when the values straddle it, else their median) or `log` (concentrations, counts; wells at or below 0 are not coloured). Labels are drawn inside the wells, smaller on a 384-well plate.
- **`show_trace`**: OTLP JSON (an `ExportTraceServiceRequest`, or the collector file exporter's JSON lines), a Jaeger JSON download or Zipkin v2 JSON, told apart by content; files up to 32 MiB and 20,000 spans. The model gets the span and service counts, the critical path, the spans with the most self time and the errors, not the spans themselves.
- **`show_flamegraph`**: folded stacks (`a;b;c 12` lines from `stackcollapse-perf.pl`, `cargo flamegraph`, py-spy `--format raw`, async-profiler `collapsed`) or a pprof profile (`.pb.gz`, `.pprof`; `sample_type` picks `cpu`, `alloc_space`, `inuse_space`... when the profile has several). The model gets the total, the hottest path and the top functions by self time.
- **`show_logs`**: JSON lines (pino, bunyan, zap, slog, tracing JSON), logfmt or plain text (log4j/logback, Python logging, env_logger, tracing's default format), sniffed from the first lines unless `format` says. The first 16 MiB and 50,000 lines are shown (the block says when the file was cut). The model gets the line and level counts, the facets and the error messages grouped by shape.

### Plugin modals

Plugins can open modal windows over the session ([plugins.md](plugins.md#appmodal-modal-windows)): a report, a gallery of screenshots, a table with a chart, a JSON document. Each has a header with its title, the plugin that opened it and a close button, and its content scrolls in both directions when it does not fit. A modal never covers the whole window: at least 20 px stay free on every side.

| Key or action | Effect |
| --- | --- |
| `Esc` | Closes the front modal (the one opened last). |
| Click on the dimmed area, or the `✕` button | Same. |
| `/modal close` | Same, from the command line. |
| Wheel, the scrollbars, `↑` / `↓`, `PageUp` / `PageDown`, `Home` / `End` | Scrolls the content. |
| Images: `fit`, `1:1`, `−`, `+` | Fit to the width, natural size, zoom. When zoomed, drag pans and `Ctrl`/`Cmd` + wheel zooms; with the image focused (click), `+`/`-`, `1` and `0` do the same. |
| JSON: click a row | Opens or closes that branch. |
| Links | Open in your browser. |

The focus goes back to where it was when the last modal closes. An approval dialog opened while a modal is up appears above it. Modals are not saved with the session.

### Simulation board

`/simulate <spec>` (or the agent's `simulate_solution` tool) opens the board of a simulated Spec in a modal at 100%. The board is drawn in real 3D by an offscreen GPU renderer; on a machine without a usable GPU adapter it falls back, automatically, to a 2.5D vector drawing (the header says which one: `3D · <adapter>` or `2.5D · <reason>`; `CREST_RENDER3D=off` forces the fallback).

The board is black with graphite chips: the top of each chip glows with the colour of its machine's state (teal for the first, usually idle, state; orange, blue, violet… for the others; red when it is down), brighter while it is handling a message, with its queue as small amber blocks. A trace lights up in the colour of the message travelling it. **Selecting a chip** dims everything it is not connected to: its traces glow in the TwoCrest coral (or in the colour of the message on them), the chips at their other end keep a thin ring, and the inspector lists those connections (`→ db (query)`, `← web (request)`) and the chip's last activity (`1.200 ms · sent query → db`, `idle → busy on request`…).

| Key or action | Effect |
| --- | --- |
| Drag, `Shift+←/→/↑/↓` | Orbits (leaves the isometric preset for perspective). In the 2.5D fallback, pans. |
| Right-drag, middle-drag, `Shift`-drag, `w` / `a` / `s` / `d` | Pans. |
| Wheel, `+` / `-` | Zooms. |
| `i`, or the `iso` button | Back to the isometric preset (orthographic, 30°). |
| Click a chip, `Tab` / `Shift+Tab` | Inspects it: state, variables, queue and its machine as a state diagram with the current state lit. |
| `Space`, `▶` / `⏸` | Plays or pauses the scenario. Playing is paced by events: at `1×` each stretch between two moments where something happens (a message sent or arriving, a component starting or finishing its work) lasts between 0.8 and 3 s, so every message can be followed; quiet periods do not stretch and bursts do not flash by. |
| `←` / `→`, `⏮` / `⏭` | Previous / next event. |
| `−` / `+` next to the speed | Slower / faster (0.1× to 8×). |
| Click or drag the bar | Scrubs; the red marks are failed assertions. |
| A failed check on the right | Jumps to its counterexample. |
| Scenario buttons, seed `−` / `+` | Shows another scenario; re-runs this one with another seed. |
| `Esc` | Closes the board. |

### Cost

The bar shows the accumulated cost of the session:

- `$0.00` before the first reply;
- the session's tokens (`48.2k tok`) if the model used has no configured price, with a notice the first time naming the model; crest ships no prices, so this is the usual value until you set `app.opt.pricing`;
- otherwise the amount, with 4 decimals below 1 USD and 2 from then on.

See [configuration.md](configuration.md#cost-and-spending-cap).

### Decision model

With Cloudflare credentials, a small decision model (Clef) chooses, before each chat prompt, which optional tools the turn gets and whether a simpler or a stronger model answers it; a notice in the log says what it changed. It also judges the problem definitions of the research flow and reads free-text answers at the flows' gates. Without credentials crest works as before. See [configuration.md](configuration.md#decision-model-cloudflare-clef).

### Chat and project menus

A right-click on a chat or a project row, or its `...` button (it shows while the pointer is on the row, and stays on the open chat), opens a menu that floats over the list: it never pushes the rows apart, and a click elsewhere or `Esc` closes it. `↑` / `↓` and `Enter` work in it too (`m` opens it from the keyboard).

- **Chat**: **New chat** (in the same project, or in none), **Branch chat**, **Rename** (the row's name becomes a field: `Enter` saves, `Esc` cancels), **Pin to top** / **Unpin**, **Move to project…** (**Add to project…** for a chat with none), **Remove from project**, **Archive**, **Delete** and **Cancel**. **Move to project…** lists your projects (never an archived one), **No project**, and **New project…**, which asks for a directory with the project picker (**Back** or `Esc` returns) and makes a project named after it with the chat in it. **Delete** asks first ("Delete this chat?"): a deleted chat is gone for good, with its history.
- **Project**: **New chat here**, its directories, **Add directory…** (the project picker), **Remove directory…** (one of its directories; a project always keeps one, so with a single directory the row says so and does nothing), **Rename** (in the row), **Pin to top** / **Unpin**, **Archive**, **Delete** and **Cancel**. **Delete** asks first and says how many chats become standalone chats: the chats are kept, only the project goes. A refused change (an empty name, the last directory) shows the store's reason in the status bar.
- **Archived**: **Archive** hides a chat, or a project with its chats, from the lists without deleting anything. The **Archived (N)** heading at the bottom of the full sidebar (folded until you click it; it does not show in the strip or the hidden sidebar) lists them, each with **Restore** and **Delete** (which asks first). Archiving the chat that is open opens another chat of its group, or a new one; archiving or deleting its project opens a new chat with no project (or the same chat again, with no project).
- **Branch**: **Branch chat** (or `Ctrl+G B`) makes a new chat, `<title> (branch)`, in the same project with a copy of the blocks up to now, and opens it. The original is not touched. A branched chat has a branch icon on its row (hover it to read where from), and its timeline starts with `Branched from "<title>" after N blocks. The original chat is unchanged.` If the original is deleted later the branch stays, and the line says it no longer exists.

When a change adds, removes or moves a chat's directories (a move, a new project, a project's directories), the open chat is opened again so its tools reach the right ones; a chat with a turn running keeps going and picks the change up when you open it again.

### Opening a project

Without a directory (`crest`, or the desktop launcher) the window opens in a **new chat with no directory**, ready to type: a [Wild Chat](#sessions-and-resuming), which answers without file tools. It is saved with its first turn, so starting crest leaves no empty chats behind. To work on code, open a project from there: `/project` (or `Ctrl+G W`) shows the **project picker**, and so does starting with `crest --pick`:

- The path field on top lists the directory it names, starting at the current one. Typing filters it: `~/src/` lists `~/src`, `~/src/cr` keeps the entries that match `cr` (`~` is your home). Hidden directories show once the filter starts with a dot.
- **Recent** projects (the workspaces with saved sessions, newest first) come first while there is no filter; one that no longer exists is shown greyed out and does not open.
- Directories that look like projects (with a `.git` or a `.crest`) are marked `◆` and listed first.

| Key | What it does |
| --- | --- |
| `↑` / `↓` | Choose a row. |
| `Enter` | Open the chosen row as the project; with no row, the typed path. |
| `Ctrl+Enter`, the **Open …** button | Open the directory being listed. |
| `Tab`, `→` | Enter the chosen directory. |
| `←` (no filter) | Go up to the parent. |
| Click / double click | Choose / enter (a recent project opens). |

A directory that cannot be read says why under the field; a project that fails to open brings the picker back with the reason. While a project opens the window says `Opening <dir>…`.

`/project` (once no turn or command runs) goes back to the picker, at the project's parent; the session is already saved. `Esc` or **Back** in the picker returns to the project as it was. Choosing another project closes this one, and everything it started (MCP servers, plugins) stops with it.

## Command line

```text
crest [OPTIONS] [DIR]
```

| Flag | Value | What it does |
| --- | --- | --- |
| `[DIR]` | directory | Workspace to open. Without it the window opens a new chat with no directory (see [opening a project](#opening-a-project)); headless runs use the current directory. |
| `--pick` | — | Opens the window in the project picker instead of a chat. Cannot be combined with `[DIR]`, `--workspace` or `--headless`. |
| `--workspace <DIR>` | directory | Same as `[DIR]`. The two cannot be combined. |
| `--headless [<PROMPT>]` | text | Runs one turn with that prompt in the terminal, without a window. Without a prompt, it goes with `--implement`, `--research` or `--simulate`. |
| `--implement <RUTA>` | Spec or `plan.json` | In headless mode, runs the implementation workflow. Requires `--headless` and cannot be combined with `--research`. |
| `--research <PROBLEMA>` | text or `resume` | In headless mode, runs the research workflow. Requires `--headless`. |
| `--simulate <SPEC>` | Spec folder, number or path | In headless mode, simulates the Spec's solution: prints every scenario's verdict and the path of its `board.html`. Requires `--headless`; cannot be combined with `--implement` or `--research`. |
| `--model <ALIAS\|ID>` | alias, role or id | Model override for **every** turn of this run (like `/model`, but permanent). |
| `--mode <MODE>` | `ask`, `auto-edit`, `plan` | Initial permission mode. Defaults to `ask`. |
| `--yes` | — | In headless mode, approves every action without asking. Does not answer workflow gates. Requires `--headless`. |
| `--new` | — | The window opens with a new session instead of resuming the last one. Cannot be combined with `--headless`. |
| `--continue` | — | In headless mode, continues the workspace's last session, with its history. Requires `--headless`. |
| `--trust-mcp <NAME>` | name | Approves the MCP server `NAME` from the workspace's `.crest/init.lua`, starts it and remembers it. Can be repeated. |
| `--trust-plugin <NAME>` | name | Approves the capabilities (network, shell) that plugin `NAME` declares, activates them in this run and remembers them until the declaration changes. Can be repeated. |
| `-h`, `--help` / `-V`, `--version` | — | Help / version. |

`crest secret set <NAME>`, `crest secret delete <NAME>` and `crest secret list` manage the keys crest keeps in its secrets file, without opening the window: see [configuration.md](configuration.md#model-providers-and-api-keys). A directory called `secret` is opened as `crest ./secret`.

Examples:

```bash
crest .                                      # window on the current directory, resumes the last session
crest                                        # window on a new chat with no directory
crest --pick                                 # window in the project picker
crest --new ~/src/api                        # window, new session
crest --mode plan --model opus .             # read-only, with Opus on every turn
crest --headless "explain what src/main.rs does" --workspace ~/src/api
crest --headless "run the tests and fix the one that fails" --mode auto-edit --yes
crest --headless "and the second failure?" --continue
crest --headless --research "add() gets negative numbers wrong"
crest --headless --research resume
crest --headless --implement 0001-negative-add
crest --headless --simulate 0001-negative-add
crest --trust-mcp tickets --trust-mcp docs
crest --trust-plugin jira --trust-plugin jsonq
```

With `make` (`WORKSPACE` defaults to `.`):

```bash
make run WORKSPACE=~/src/api
make run-headless PROMPT="list the project's TODOs" WORKSPACE=~/src/api
```

### Exit codes

| Code | Window | Headless (turn) | Headless (workflows) | Headless (`--simulate`) |
| --- | --- | --- | --- | --- |
| 0 | Closed normally. | The turn finished. | The workflow completed. | Every scenario passed. |
| 1 | The window could not open. | The turn failed (model error, more than 50 model calls in one turn). | Aborted, sent back to the Spec, a step error, or stdin closed at a gate. | A scenario failed, or no simulation (unknown Spec, no valid model). |
| 2 | The workspace cannot be opened. | Unusable config (workspace, missing API key) or invalid arguments. | The workflow could not be opened (target, database) or invalid arguments. | Unusable config or invalid arguments. |
| 130 | — | Interrupted with `Ctrl+C`. | — (see below) | — |

## Headless mode

`crest --headless "<prompt>"` runs **one** turn and prints its events to the terminal:

- the text, streamed;
- the thinking, collapsed to one line;
- one line per tool and status;
- the colored diffs;
- notices and errors;
- at the end, the token usage.

Each approval shows the diff or the command and asks:

```text
Allow edit_file src/lib.rs? [y]es / [s]ession edit_file(src/*) / [p]roject edit_file(src/*) / [e]dits (writes only) / [n]o:
```

The rule after `[s]ession` and `[p]roject` is the one crest proposes for that call, and it cannot be changed here: `cargo test *` for `cargo test -p ui`, the file's folder (`src/*`) for an edit, the exact command for shells and interpreters (`sh -c …`, `python -c …`, `npx …`), any input for an MCP or plugin tool. `[e]dits` only appears for writes.

| Answer | Effect |
| --- | --- |
| `y`, `yes` (Spanish aliases: `si`, `sí`) | Approve once. |
| `s`, `session`, or `a`, `always` (aliases: `sesion`, `sesión`, `siempre`) | Approve and allow the shown rule for the rest of the session. |
| `p`, `project` (alias: `proyecto`) | Approve and allow the shown rule in this workspace for good: it is written to `.crest/permissions.local.toml`. |
| `e`, `edits` (alias: `ediciones`) | Approve and switch the session to `auto-edit` mode: the next edits are not asked. Commands still are. |
| `n`, `no`, or an empty line | Reject. |

Any other answer asks again. If stdin closes, the action is rejected. With `--yes` everything is approved and logged as `approved by --yes: <tool> <subject>`.

Answers can also be piped in: if stdin is not a terminal, crest echoes every line it reads so it shows up in the transcript.

```bash
printf 'y\n' | crest --headless "add a test for parse()" --workspace .
```

`Ctrl+C` during a headless turn:

- the first one cancels the turn (`^C interrupting the turn (again to quit)`) and exits with 130 after saving the session;
- the second one exits immediately with 130.

An `ask_user` form is asked field by field on the terminal: each shows its label (`*` when required), description and options. `Enter` alone keeps the default or skips an optional field, a choice takes the option's number or value (several separated by commas), a boolean `y` or `n`, and a text area reads lines until one with a single `.`. A value the field does not accept is explained and asked again; `/cancel` cancels the form. When stdin is not a terminal (piped input, CI) nobody can answer, so every form is cancelled with that reason and the model goes on without it. The new blocks print one dim line each (`[computed: Welch two-sample t-test]`, `[dataset: data/cars.csv]`, `[molecule: CCO]`...).

With `--research` and `--implement`, however, `Ctrl+C` kills the process: there is no orderly cancellation, and the workflow stays at its last checkpoint.

Without an API key, headless mode exits with the key error and code 2. The window, by contrast, opens anyway and shows that error as its first block.

## Project instructions (`AGENTS.md` and `CLAUDE.md`)

crest follows the instructions a project already keeps for coding agents, so a repository set up for Claude Code, Cursor, Codex or any other `AGENTS.md` tool works in crest unchanged.

- **What is read**, from general to specific (a later file wins where they disagree):
  1. `~/.claude/CLAUDE.md`
  2. `~/.config/crest/AGENTS.md` (`%APPDATA%\crest\AGENTS.md` on Windows)
  3. `AGENTS.md`, `CLAUDE.md` and `CLAUDE.local.md` at the workspace root.

  They go into the system prompt under `# Project instructions`. A chat with no directory reads only the first two.
- **Subdirectories**: an `AGENTS.md`, `CLAUDE.md` or `CLAUDE.local.md` in a subdirectory applies to its subtree. It is not put in the prompt up front: the first time `read_file`, `edit_file`, `write_file`, `tree` or `grep` touches a path under it, crest attaches the file to that tool's result, wrapped in `<instructions path="…">`. It is attached once per conversation.
- **Imports**: `@path` in a file (relative to that file, absolute, or `~/…`) inlines the file it names, up to 5 levels deep, as `CLAUDE.md` does. `@` words inside code spans or fenced blocks, and words that name no file (`@types/node`), are left as text. A project file can only import files inside the workspace, so a cloned repository cannot pull `@~/.ssh/id_rsa` into the prompt; your own files in your home can import anything.
- **One copy of each rule**: a file already read (the same path, a symlink to it, or the same text) is skipped, so a `CLAUDE.md` holding only `@AGENTS.md`, or a symlink to `AGENTS.md`, adds nothing. Keeping the rules in `AGENTS.md` and a one-line `CLAUDE.md` is the way to share them between tools.
- **Changes apply at once**: the files are checked before every model call, and an edited file (by you, or by the agent with `/init`) is in the next request. Each file is cut at 40 KB, with a startup warning.
- **Compaction**: the root and user files live in the system prompt, so compaction never drops them. Subdirectory files that were in compacted turns are named in the summary and attached again the next time a tool works under them.
- The implementation and research workflows and the `task` subagent follow the same files. `/help` (section 8) lists the ones loaded.

### Rules (`.claude/rules`)

Rules are Claude Code's way to split instructions into topic files. crest reads every `.md` file under a `rules/` folder, subfolders included, in alphabetical order:

| Folder | Applies to |
| --- | --- |
| `~/.claude/rules/`, `~/.config/crest/rules/` | every project (after your own `CLAUDE.md` / `AGENTS.md`) |
| `.claude/rules/`, `.crest/rules/` in the workspace | this project (after its root `AGENTS.md` / `CLAUDE.md`) |

- **A rule without `paths`** joins the system prompt like a `CLAUDE.md`, after the files of its level.
- **A rule with `paths`** applies to the files its globs match, relative to the workspace root. Like a subdirectory's file, it is attached to the result of the first `read_file`, `edit_file`, `write_file`, `tree` or `grep` on a matching path, once per conversation:

  ```markdown
  ---
  paths:
    - "src/api/**/*.ts"
    - "lib/**/*.{ts,tsx}"
  ---
  Validate every request body with the shared schema.
  ```

  `*` stays in one folder, `**` crosses folders, `{a,b}` is either. `paths` may also be a single string (`paths: src/**/*.rs, docs/*.md`).
- Rules take `@path` imports, are read once each (the same file or text is skipped) and are cut at 40 KB, like the other files. A changed, added or removed rule applies on the next request. Symlinked folders are followed; a project rule that points outside the workspace is not read.
- Frontmatter that is not valid YAML gives a startup warning, and the rule then applies everywhere. `/help` (section 8) lists every rule, with its `paths`.

## Skills and custom commands (`.claude/skills`, `.claude/commands`)

A skill is a folder with a `SKILL.md`: instructions for one kind of task (review a change, fill a PDF form, write the standup) and the files they use. crest reads the skills and custom commands written for Claude Code unchanged. The model sees each skill's name and description and loads one with the `skill` tool when a request matches it. You run one yourself as `/name [arguments]`.

```markdown
---
name: review-pr
description: Reviews the current branch's changes against our checklist
argument-hint: "[focus]"
allowed-tools: Bash(git diff:*), Bash(git log:*), Read
---
Review the changes below. Focus on $ARGUMENTS.

Changes: !`git diff main...HEAD --stat`

Follow checklist.md in this skill's folder.
```

**Where they are**, in order of precedence (when two share a name, the first wins; as in Claude Code, your own win over the project's):

1. Yours: `~/.claude/skills/<name>/SKILL.md`, then `~/.config/crest/skills/<name>/SKILL.md`, then the commands `~/.claude/commands/*.md` and `~/.config/crest/commands/*.md`.
2. The workspace's: `.claude/skills/`, `.crest/skills/`, then `.claude/commands/`, `.crest/commands/`.
3. The `.claude/skills` of a subdirectory (a package in a monorepo), from the first time a file tool works under it.

A custom command (`commands/<name>.md`, also in subfolders) is a skill without a folder. A skill that a built-in command already names (`/help`, `/model`...) is not loaded, nor is one whose name is not 1-64 letters, digits, `-` or `_`; each gives a startup warning. Added, edited and removed skills are picked up on the next turn.

**Frontmatter** (every key is optional):

| Key | What it does |
| --- | --- |
| `name` | The name (`/name`). The folder's name, or the file's, by default. |
| `description` | What it is for: the model decides from it. The first paragraph of the body by default. |
| `when_to_use` | More on when to use it, added to the description. |
| `argument-hint` | What the arguments are, shown in the palette (`/review-pr [focus]`). |
| `disable-model-invocation` | `true`: only you run it; the model does not see it. |
| `user-invocable` | `false`: only the model loads it; it is not a command. |
| `allowed-tools` | Tools it may use without asking, until the turn ends: `Bash(git diff:*)`, `Read`, `Edit`, `Write`, `Grep`, `Glob`, `WebFetch`, `mcp__server__tool`, or crest's own notation (`run_command(cargo test *)`). |
| `model` | The model of its turn when you run it (an alias, a role or an id). |
| `context: fork` | Runs it in a subagent: only the subagent's report comes back. |
| `agent` | The subagent of a forked skill: `Explore` or `Plan` (read-only, as the `task` tool), anything else the chat's agent with your approvals. |

`hooks` is not supported (a warning says so); other keys are ignored.

**The body**:

- `$ARGUMENTS` is what follows `/name` (or the model's `args`); `$ARGUMENTS[0]` and `$0` are its first word (quotes group words), `$1` the second... When the body names no argument, the arguments are added at the end as `ARGUMENTS: …`.
- `${CLAUDE_SKILL_DIR}` is the skill's folder, `${CLAUDE_SESSION_ID}` the session's id.
- `` !`command` `` runs before the model reads the skill, in the workspace, and is replaced by its output (60 s at most). A command line with pipes or `&&` runs in the shell of `/!`. Commands are checked like `run_command`: read-only `git` commands and those the skill's `allowed-tools` (or your rules) allow just run; for any other, loading the skill asks first, listing the commands. A denied command (plan mode, a deny rule) is not run and the body says so.
- The model gets the skill's folder and the list of its other files, and reads them with `skill` too (`file: "checklist.md"`), even when the skill lives outside the workspace; nothing outside the skill's folder can be read that way.

**What `allowed-tools` grants** lasts until the turn ends, and works like an "allow always" rule: a deny rule and plan mode still win. A skill from the repository (`.claude/skills` in the workspace or a subdirectory) that pre-approves more than reading (`Bash`, `Edit`, `Write`, `WebFetch`, an MCP tool) must be approved when it is loaded, naming what it pre-approves; "allow always" remembers that skill with that list. Your own skills are trusted.

**Running one**: `/name [arguments]` sends the line as your prompt and loads the skill (a `skill` call in the timeline) before the model answers. A skill's `model` runs that turn, unless you picked one with `/model <alias>`. The palette lists the skills you can run under **Skills**; `/skills` opens the help on them, and `/help` (section 8) lists each one with its file. Built-in commands, then the commands of `init.lua` and plugins, take a name before a skill does.

**Compaction**: the skills loaded in compacted turns are named in the summary, so the model loads them again if the work goes on.

## Background agents (`/agent` and `&`)

A subagent can work in the background while you keep chatting with the main agent: a long search, a review, a refactor in another corner of the code.

- **Start one** with `/agent <what to do>`, or begin the line with `&` (`& find every place we parse dates`). `/agent explore …` and `/agent plan …` start a read-only one (the `task` subagent: it only reads and searches and never asks you anything); the default has the chat's tools, permissions and `AGENTS.md`, and its edits and commands ask in the usual dialog, titled with its name (`agent #2 · … · Allow edit_file?`). It does not see the chat: write the job as you would for a colleague.
- **The model starts them too**: `task` (read-only) and the skills with `context: fork` take `background: true` for jobs the model does not need right away. A forked skill you run with `/name` goes to the background by default.
- **Its block** in the timeline (`agent #1 · …`) shows its job, its latest tool calls while it works, and its report when it ends; `Enter` expands it, `y` copies the report.
- **When it ends**, its report goes to the main agent: a turn that is running reads it at its next model call; if the chat is idle, crest starts a turn for it, and the agent goes on with the work or tells you what it found. An agent you stopped yourself reports nothing.
- `/agents` lists them; `/agents stop <n>` (or `stop all`) stops them. `Ctrl+C` interrupts the chat's turn, not the agents. At most 4 run at once.
- They live with the window: closing crest stops them, and the headless mode (`--headless`) runs every subagent while its turn waits.

## Sessions and resuming

- Each session (the history sent to the model, the timeline and the "always" rules) is saved in SQLite (`~/.local/share/crest/sessions.db`) **after every turn**.
- **Window**: opened on a directory, it resumes the **workspace's last session** (identified by the directory's canonical path); opened without one, it starts a new chat with no directory. It redraws its timeline and shows "previous session resumed (N turns); `crest --new` starts a new one". With `--new` it starts blank, and `/clear` does the same without closing.
- **Headless**: each run is a new session unless you pass `--continue`, which picks up the workspace's last session (the same one the window would open).
- Old sessions are never deleted. The **chats sidebar** at the left of the window lists the projects and their saved chats: a click (or `Enter` with the sidebar focused, `Ctrl+Tab` until it has the focus) opens one, `Ctrl+G n` / `Ctrl+G b` go to the next or previous chat of the same group (a project, or the chats in none), `Ctrl+G c` starts a new one where the open chat is, a right-click or the `...` of a row (or `m`, `F2`, `Delete`, `Ctrl+G ,`, `Ctrl+G x`) opens its [menu](#chat-and-project-menus), where you rename, pin, move, branch, archive or delete one (in the name field `Enter` saves, as does leaving the field or clicking elsewhere after a change, and `Esc` cancels; the list shows the new name at once, even when a turn of that chat is still running and the save waits for it), and `Ctrl+G s` cycles the sidebar through three widths. It opens **hidden**: only the Crest mark shows, top left, and the conversation uses the whole window below it. Hovering the mark (or moving the focus onto it) shows the strip's rows as a bar that floats over the conversation (nothing moves); leaving hides them again. Clicking the mark opens the **full** sidebar (240 px: new chat, a **Search** field that filters chats by title, then the **projects** with their chats and, under **Wild Chats**, the chats that are in no project), and the mark there hides it. A project row shows its name, `N dirs` when it has more than one directory, and a `+` that starts a chat in that project (in its first directory, with all of its directories as the chat's workspace); the **New chat** button of the sidebar and the strip starts a chat in no project and with no directory. A chat opened in a directory (`crest DIR`, or the project picker) joins the project of that directory, which is made the first time and named after it; chats saved before projects existed are put in theirs when they open. The **strip** (48 px) keeps the mark, new chat, search, the projects button and one initial per project; hovering an initial shows the project's name, and clicking it opens that project's newest chat. The prompt and the status bar always span the whole window under the sidebar.
- The accumulated cost is not saved: a resumed session starts at `$0.00`.
- **Compaction**: when the estimated context exceeds 80 % of 200,000 tokens, crest summarizes the old turns with the `compact` role, keeps the 2 most recent ones and shows `history compacted: N turns → summary`. If the API replies that the context is too long, it compacts and retries once. The threshold is not configurable.
- A turn can make at most 50 model calls. Beyond that, it fails.

## Agent tools

| Tool | Input | Effect |
| --- | --- | --- |
| `list_files` | `glob?`, `limit` (500) | read |
| `find_file` | `query`, `limit` (20) | read |
| `tree` | `path?`, `depth` (3) | read |
| `grep` | `pattern`, `path?`, `glob?`, `fixed`, `ignore_case`, `word`, `context` (2), `limit` (100) | read |
| `read_file` | `path`, `offset?`, `limit?` (2000 lines; without a range it does not read binaries or files over 2 MiB) | read |
| `edit_file` | `path`, `old`, `new` (`old` must appear exactly once) | write |
| `write_file` | `path`, `content` | write |
| `run_command` | `command`, `args[]`, `timeout_s` (120). No shell, at the workspace root. | execute (read for some `git` commands) |
| `show_chart`, `show_table`, `show_mermaid`, `show_markdown`, `show_plot` | the block's data | read |
| `stats_describe`, `stats_test`, `stats_regress`, `stats_correlate`, `stats_distribution`, `stats_contingency`, `stats_bootstrap`, `stats_forecast` | `data` (`path` of a CSV/TSV, `delimiter?`, or inline `columns`) and the request (variables, test, `y`, `x`, `group`, method, `seed`, `horizon`...) | read |
| `stats_power` | `test`, two or three of `n`, `effect` (or `p1`, `p2`), `alpha`, `power`; `groups?`, `alternative?`, `solve_for?` | read |
| `stats_ab_test` | `control` and `treatment` (`visitors`, `conversions`, `name?`), `expected_split` (0.5), `conf_level?`, `looks?`, `planned_visitors?`, `minimum_lift?` | read |
| `solve_lp` | `sense`, `objective`, `variables[]` (`name`, `lower?`, `upper?`, `integer?`, `binary?`), `constraints[]` (`expr`, `name?`) | read |
| `solve_equations` | `equations[]`, `unknowns[]` (`name`, `guess?`), `range?`, `tolerance?`, `max_iterations?` | read |
| `monte_carlo` | `inputs[]` (`name`, `distribution`, `source?`, `unit?`), `model?`, `output?`, `unit?`, `samples` (10000), `seed` | read |
| `cash_flow` | `flows[]`, `rate`, `finance_rate?`, `reinvest_rate?`, `currency?`, `period?` | read |
| `decision_matrix` | `criteria[]` (`name`, `weight`, `direction`), `options[]` (`name`, `scores[]`), `normalization?` | read |
| `calc` | `lines` (`name = expr`, in order), `significant_digits` (6) | read |
| `convert` | `value?`, `from`, `to`, `uncertainty?`, `significant_digits` (6) | read |
| `ask_user` | `schema` (a JSON Schema object), `title?`, `description?`, `submit_label?`: waits for the answer. A missing title comes from the description's first sentence or the first field; unknown keys are ignored, `questions` stands for `schema` and a flat schema (`properties` at the top level) is accepted | read |
| `show_test_report`, `show_findings` | `path` of a JUnit XML or libtest/nextest JSON file / a SARIF file (32 MiB at most); `title?` for the report | read |
| `show_wavedrom` | `source` (WaveJSON; JSON5 style accepted) | read |
| `show_dataset` | `path` (CSV, TSV, JSON lines, Parquet), `rows` (20, at most 200) | read |
| `show_molecule` | `smiles`, `name?`, `claimed_formula?` | read |
| `show_plate` | `format` (96 or 384), `wells` (`well`, `value?`, `label?`), `value_label?`, `title?`, `scale?` (`sequential`, `diverging`, `log`), `center?` | read |
| `web_search` | `query`, `max_results?` (1–10; `app.opt.web.max_results`, 8, by default): title, URL and snippet of each result | network, no approval |
| `web_fetch` | `url` (http or https): the page as text, with its final URL and title | network, no approval |
| `task` | `description`, `prompt`: launches a read-only subagent with the `explore` role (at most 25 calls, with the web tools when they are on) that returns a summary | read |
| `simulate_solution` | `spec`: a folder of `.crest/specs/`, its number or its path. Simulates the solution of that Spec, records the results in its folder and opens the board in the window; returns the verdicts | write |
| `mcp__<server>__<tool>` | the server's schema | the server's `effect` (execute by default) |
| plugin tools | their `schema` | their `effect` (execute by default) |

### Researching on the web

Ask for it in plain words ("investigate how other crates solve X", "compare A and B", "what changed in version N"): the model searches with `web_search`, reads the best pages with `web_fetch`, searches again where the answer is incomplete, and can split a broad question into `task` subagents that research in parallel. It cites the URL of each source, and after the answer a **Sources** block lists the pages it read (clickable in the window; in headless mode, a numbered `sources:` list). The searches run on your machine with curl; see [configuration.md](configuration.md#web-search) for the backend, the domains and how to turn the web off.

All paths are relative to the workspace. A path that leaves it, even through a symlink, fails, and so does a sensitive path. A chat in a project has all the project's directories as its workspace: a relative path is the first directory's, `read_file`, `edit_file` and `write_file` take an absolute path under any of the others (a path under none is outside the workspace), `run_command` runs in the first (it has no directory argument), and the searches (`list_files`, `find_file`, `grep`, `tree`) look in all of them: the paths of the first directory are relative and those of the others absolute, so each can be given to `read_file` as it is, the limits (`limit`, `depth`) apply to the merged answer, and a `[directories: …]` note says which is which. `grep` and `tree` take an absolute `path` to search one directory of the project (or a folder in it), and `tree` without a path shows each directory as a top-level folder named after it. The ignore files and the sensitive-path patterns apply to each directory. A directory that is missing or cannot be read is skipped with a `[name: not searched (…)]` note and the others still answer; with a single directory nothing changes. The file tree panel and the `@` list use the same searches, so they show every directory (the panel watches only the first directory, so it refreshes by itself only after a change there). A chat opens with the directories its project has at that moment; one added or removed later is seen the next time the chat opens. A chat that is in no project and has no directory answers without tools; a tool that needs a directory says `this chat has no directory; ask the person to choose one or add the chat to a project`. A chat like that keeps nothing of its own on disk but its history; the folder `chats` that crest creates next to the session database only holds the settings the chat starts with, and no tool can read it. Each result is truncated to about 32 KB, with the note `N more results; refine the search`.

## MCP servers and trust

Servers are declared in Lua ([plugins.md](plugins.md#appmcp-mcp-servers)) or saved by the [manager](#mcp-servers-mcp) in `mcp.json` next to each `init.lua` ([configuration.md](configuration.md#mcpjson)). Their tools appear as `mcp__<server>__<tool>` and go through the same approvals as everything else, according to the server's `effect`.

- **Global config and plugins**: they start when crest opens.
- **Workspace config** (`.crest/init.lua`, or a `.crest/mcp.json` you did not write from the manager): they **do not start** until you trust them, because running them means running a program or contacting a URL chosen by whoever wrote the repository. Until then you see the notice:

  ```text
  workspace MCP server `tickets` not started: it would connect to https://tickets.example.com/mcp. If you trust it, start crest with `crest --trust-mcp tickets` (remembered for this workspace)
  ```

  To trust one:
  - `crest --trust-mcp tickets` approves it and starts it in this same run;
  - `/mcp trust tickets`, or **Trust and start** in the manager, approves it and starts it right away.

  The approval is stored in `~/.local/share/crest/mcp-trust.json`, per workspace and with the exact transport (command, arguments, environment, URL, headers). If the repository changes the declaration, it becomes pending again. To revoke it, delete the entry from the file.
- On startup, crest waits up to 5 s for the servers to be ready. One that fails or is slow is reported as a notice, and crest carries on without it.

## Plugin capabilities and trust

A plugin can ask to make HTTP requests to some hosts or to run some programs by declaring capabilities with `app.plugin` ([plugins.md](plugins.md#capabilities)). Nothing is active until you approve it. On startup each pending declaration shows a notice:

```text
plugin `jira` requests network: jira.example.com; shell: jq — approve with `crest --trust-plugin jira` or `/plugin trust jira`
```

- `crest --trust-plugin jira` approves it for this run and remembers it.
- `/plugin trust jira`, from the window, approves it and activates it immediately.
- `/plugin list` shows every declaration and its state.

This applies to plugins of the global config too, not only to the workspace's. The approval is stored in `~/.local/share/crest/plugin-trust.json` with the plugin's name, its file and the exact list: if the plugin asks for something else, it becomes pending again. Until then, its calls to `app.http`, `app.shell.run` or `app.secret` fail with an error that says how to approve it, and the model sees that error. The tools of the plugin keep going through the normal approvals.
