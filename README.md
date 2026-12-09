# To-Do Chat

Text a task like you text a friend. It lands on a kanban board, synced between your Mac and your Android phone with [Matrix](https://matrix.org).

- 💬 **Chat in, board out.** "buy oat milk and eggs tomorrow" becomes two tasks in To Do.
- ✅ **Say it is done.** "done with the eggs" moves the task to Done, with a small celebration.
- 🖼️ **Photos.** Send a photo with a caption. The photo goes onto the task card.
- 🔄 **Synced and private.** One Matrix account, one end-to-end encrypted room.
- 🔋 **Light.** The AI model is optional, loads only while it reads a message, and frees its memory 30 seconds later.
- 🤖 **Agents.** An MCP server lets AI agents add and move tasks.
- ⚡ **Instant send.** Your message shows at once. "Reading…" shows until the tasks are added.
- ✍️ **Your title style.** Clear, short titles, optional emojis (🦷 Call dentist) and your own rules for the AI.
- 🗂️ **Kanban or List.** Drag cards between columns or rows, on desktop and on phones.
- 🔍 **Search.** Ctrl/Cmd+F finds old messages and tasks.

## How it works

```
 Mac app ─┐                                 ┌─ Android app
          │   Matrix room "Inbox" (E2EE)    │
          ├── m.room.message  (your chat) ──┤
          └── app.todochat.task (board) ────┘
                        │
                  todochat-mcp (agents, own bot account)
```

- **One account, two devices.** Your Mac and your phone log in to the same Matrix account. Matrix syncs everything.
- **The sending device parses.** Only the device that sent a message turns it into tasks. So a task is never added twice.
- **Messages from other Matrix apps work too.** No iPhone app? Send to the Inbox from Element or any Matrix app. An open To-Do Chat device (the one with the AI model goes first) claims the message with a small `claim` event, then turns it into tasks. Turn it off in **Settings › Sync**.
- **Opens at once.** Each device keeps a local copy of the Inbox (`inbox.cache` in the app data folder, only readable by you). The app shows it right away, then downloads only the new events. With the extra lock, the copy is sealed with the same key.
- **Extra lock (optional).** Matrix already encrypts the room. In **Settings › Sync** you can also turn on a passphrase lock: tasks and messages sent from To-Do Chat are sealed with XChaCha20-Poly1305 and a key made from your passphrase (Argon2id). The server, even a hacked one, sees only random text. Each device asks for the passphrase once. Photos and messages from other Matrix apps use Matrix encryption only. If you forget the passphrase, sealed items are lost.
- **The board is a log.** Each board change is a small `app.todochat.task` event. Every device replays the events and gets the same board.
- **Replies are not messages.** "Added 2 tasks" under your message is built from the task events, so the room stays clean.

## Repository layout

| Folder | What it is |
| --- | --- |
| `crates/todo-core` | Task model, board, event format, and the **Lite** parser (rules, no model). |
| `crates/todo-llm` | Optional on-device AI parser. `LazyModel` loads on demand and unloads when idle. Feature `llama` adds llama.cpp. |
| `crates/todo-sync` | Matrix: login, the Inbox room, messages, photos, board events, and the shared timeline. |
| `crates/todo-mcp` | `todochat-mcp`, the MCP server for agents. |
| `app/ui` | The app screens (HTML, CSS, JS). Open `index.html` in a browser for a demo mode. |
| `app/src-tauri` | The Tauri 2 app for macOS and Android. |

## Try the UI without building anything

Open `app/ui/index.html` in a browser. It runs in demo mode with sample tasks. Nothing is synced.

## Run the tests

```bash
cargo test --workspace
```

## Build the Mac app

You need Rust, Node 20+, and Xcode Command Line Tools.

```bash
cd app
npm install
npm run dev
```

For a release build:

```bash
npm run build
```

To include the on-device AI model support:

```bash
npm run build:smart
```

## Build the Android app

You need Android Studio with the NDK, and these Rust targets:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

Then, one time:

```bash
cd app
npm run android:init
```

And to build an APK:

```bash
npm run android:build
```

`android:build` first runs `android:prepare`: it copies the launcher icons (`app/src-tauri/icons/android/`, made by `icons/make_android_icon.py`), the black start screen, the "New task" shortcut and `MainActivity.kt` (all in `app/src-tauri/android/`) into the Android project.

The APK is in `app/src-tauri/gen/android/app/build/outputs/apk/universal/release/`. Gradle makes it unsigned; sign it with `apksigner` (from the Android build tools), or install a debug build with `npm run tauri android build -- --debug`.

On Linux without Android Studio, the command-line tools are enough: install `platform-tools`, `platforms;android-35`, `build-tools;35.0.0` and `ndk;27.2.12479018` with `sdkmanager`, then set `ANDROID_HOME` and `NDK_HOME`.

The default Android build is the **Lite** build: no model inside, so the app stays small. Your Mac (with the smart build) can do the AI work.

## The AI model (optional)

- **Settings › AI and battery › How tasks are written:** clear titles, emojis and your own rules. The rules go into the model prompt. Clear titles and emojis also work in Lite, with simple rules.
- Put a small GGUF model at `<app data folder>/models/model.gguf`, then turn on **Settings › AI and battery › Smart parsing**.
- Good small choices: Qwen3 0.6B or Gemma 3 270M/1B, quantized to Q4. They are about 200 MB to 800 MB.
- The model output is forced into JSON with a grammar. If the model fails, the Lite rules are used.
- Battery: no model, thread or timer exists while you are not sending messages.

## Let AI agents add tasks (MCP)

1. Make a second Matrix account for agents, for example `@mytodo-bot:matrix.org`.
2. Invite it to your Inbox room (from the app you use for Matrix, for example Element). `todochat-mcp` accepts the invite by itself.
3. Log it in once:

   ```bash
   TODOCHAT_PASSWORD='bot password' todochat-mcp login --homeserver matrix.org --user @mytodo-bot:matrix.org
   ```

4. Add the server to your agent's MCP config:

   ```json
   { "mcpServers": { "todochat": { "command": "todochat-mcp", "args": ["serve"] } } }
   ```

Tools: `add_task`, `list_tasks`, `move_task`, `complete_task`.

If the extra lock is on, give the agent the passphrase too: set `TODOCHAT_PASSPHRASE` in its environment.

To try it without Matrix: `todochat-mcp serve --local board.json`.

## Status and next steps

Works now:

- Lite parser: lists, dates, times, priority, "done with…"
- Board replay, custom tile colors, done animation
- Pointer-based drag and drop (mouse and touch), reorder in a column
- Box select cards like Finder (drag on empty board space), or Cmd/Shift-click; drag one to move them all; Esc clears, Delete archives
- Drag a card onto the open Notes panel to make it a note
- Drag the edge of the board or notes panel to resize it (double-click the edge to reset)
- Drags show at once; moves go to Matrix in one batch after 1.5 s of quiet (at most 5 s later)
- Pick a view from the dropdown next to "Board" (or press V). Views:
  - **Desk** (default): a pile, work areas and a slim out tray. Slide a note right as you get further. Edit desk: rename, recolor, resize, add and delete areas.
  - **Orbit**: the closer to the glowing core, the further along. Drop on the core to finish.
  - **House**: rooms are areas. Walk a task out the door to finish it. Edit rooms: move, resize, add, rename, recolor, delete.
  - **Kanban**, **List**, **Agenda** (week strip and days), **Focus** (one task, 25 min timer)
  - Where a task sits and how far along it is (`progress`) sync to all devices. The house plan syncs too.
- Notes panel: opens on the right with the Notes button, so chat, board and notes can all be open. Each note shows when it was sent and has a ⋯ menu: copy, show in chat, make it a task, color, archive, delete. The AI tells notes from to-dos. Flip one in the reply if it guessed wrong.
- Undo done, archive page (finished tasks on top, archived below) (the message stays in the chat), "Archive all" for done
- Instant send with a "Reading…" state; parsing and sending run at the same time
- Accent color: presets or any color you pick
- Title style (tidy titles, emojis, custom AI rules), chat search
- macOS 26 style app icon (`app/src-tauri/icons/make_icon.py` draws it; `npx @tauri-apps/cli icon` makes every size). For Dark/Tinted/Clear icon styles, build an Icon Composer icon from `icons/composer/` (steps in its README)
- Matrix login, encrypted Inbox room, text and photo messages, live sync with retry
- MCP server (local file or Matrix)
- On-device model support (llama.cpp) behind a feature flag

Not done yet:

- More views: Matrix, Day, Garden (designs are on the design canvas)
- In-app model download (today you copy the file by hand)
- Push notifications on Android (today the app syncs while it is open)
- Room key backup, so a brand-new device can read old encrypted history
- "Mac improves Lite tasks": when the phone uses Lite rules, the Mac could refine the task later
- Signed and notarized release builds
