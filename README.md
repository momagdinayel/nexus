# NEXUS

**A local, careful clean-up tool for your files.** NEXUS finds identical files and folders, shows you where the clutter is, and moves what you choose into an archive. It never deletes anything, always shows a preview first, and every move can be undone.

It runs on **macOS and Windows**, as a desktop app with a menu-bar / system-tray item and as a command-line tool, both built on the same Rust core.

> **Status: early (v0.1).** It is used day to day by its author on a Mac. The Windows build compiles and passes its automated tests, but has not yet had a long run on a real Windows PC. Treat both as a personal tool, not a finished product, and keep backups of anything important.

---

## Contents

- [What it does](#what-it-does)
- [Safety model](#safety-model)
- [Screens](#screens)
- [Install](#install)
- [Using the app](#using-the-app)
- [Auto-organize rules](#auto-organize-rules)
- [Command line](#command-line)
- [Where NEXUS keeps things](#where-nexus-keeps-things)
- [Platform notes](#platform-notes)
- [Build from source](#build-from-source)
- [How it works](#how-it-works)
- [Roadmap and ideas](#roadmap-and-ideas)
- [Known limitations](#known-limitations)

---

## What it does

You pick folders. NEXUS scans only those, and opens on a **Home** screen and shows these views of what it found:

| View | What it shows |
|---|---|
| **Home** | What needs attention at a glance: rules with files waiting, duplicates from the last scan, your most recently changed projects, and what the archive holds. Needs no scan to show the archive and rules. |
| **Quick search** | `⌘K` / `Ctrl+K` from anywhere: type part of a file or project name from your last scan and jump to it. Searches names and folders only; never file contents. |
| **True duplicates** | Files with identical content, whatever they are named. Confirmed by a full-content hash, never by name or size alone. |
| **Duplicate folders** | Folders whose files are mostly byte-for-byte copies of another folder (for example a project and its backup). |
| **Similar names** | *Candidates only*: `report_v2.docx` next to `report.docx`, `(1)` and `copy` suffixes, a `.zip` beside its extracted folder. NEXUS does not claim which one is newer or correct. |
| **Projects** | A project hub. Folders recognised as software projects (`package.json`, `pom.xml`, `Cargo.toml`, `.git`, ...), newest first, each with its branch, remote, and when it last changed (build output and dependency folders ignored). One click opens it in VS Code, IntelliJ, Terminal or your file manager; **Check changes** counts uncommitted files. Flags the same project name in several places. |
| **Sensitive names** | Files whose *names* suggest secrets (`credentials`, `.env`, `*.pem`, ...). Contents are never opened. This is a hint, not a security scan. |
| **Git check** | Every Git project at once: files not committed, commits not pushed, and repositories in odd places (for example one in your home folder). Read-only. |
| **Archive** | What the archive holds batch by batch, biggest first, with undo. Emptying it stays your job. |
| **Only here?** | For each project: is there a copy somewhere else (a Git remote, a synced OneDrive/Dropbox/iCloud folder) and is the latest work in it? It reports what it *found*; it cannot see Time Machine, external drives or company backups, so it never says "not backed up". |
| **Pictures** | The same picture saved twice, at another size or re-compressed. Candidates only. |
| **Rules** | Your own "files like this in that folder go there" rules, with a live count of what is waiting. |
| **History** | Everything NEXUS has moved, with one-click undo. |

From those views you can tick files and **archive** them: they are moved (not deleted) into one archive folder, after a preview.

## Safety model

This is the part to read if you are deciding whether to trust it with your files.

- **Nothing is ever deleted.** Files are *moved* to the archive folder. Emptying that folder is something only you do.
- **Preview first, always.** Archiving and rules show exactly which files go where before anything moves.
- **Undo restores every file** to where it was. Undo never overwrites: if something new now sits at the old location, that file stays safe in the archive and is reported.
- **Duplicates are proven, not guessed.** Size narrows the candidates, a partial hash narrows them again, and only a full BLAKE3 hash match is reported as identical.
- **At least one copy always stays.** The app will not let you tick the last remaining copy of a duplicate group.
- **Only folders you choose are scanned.** There is no default scan. Symlinks are never followed out of a chosen folder, and are never moved.
- **Cross-drive moves are verified.** If a file must be copied to another drive, the copy is hash-checked against the original before the original is removed. A failed, partial or corrupted copy is cleaned up and the original is left alone. A file held open by another program is not removed.
- **Cloud-only files are skipped.** OneDrive / iCloud "online-only" placeholders are never read, scanned or moved (by the scan, by archiving and by rules), so nothing can silently download gigabytes.
- **Overlapping folders and hard links are handled.** Choosing a folder and one of its subfolders lists each file once. Names that are hard links to the same file (macOS and Linux) are shown together but counted as one file, so the "can be freed" figure is never inflated by space that archiving would not actually free.
- **An incomplete scan says so.** If a folder cannot be read (permissions, a drive that went away), the app and the CLI show a warning listing it. Nothing is silently left out.
- **No overwrite, no rename.** If a destination file with the same name exists, that file is skipped and reported.
- **Local only.** There is no account and no telemetry. No AI is used, and file contents and file names are never sent anywhere. The one thing that touches the network is the **Check for updates** button in the footer: it makes a single request to this repository's public releases page, sends nothing about you or your files, only when you press it, and downloads or installs nothing unless you then press **Install update**. File *names* flagged as sensitive are shown only to you.
- **The watcher never moves files.** The menu-bar monitor only counts what is waiting. Moving always needs your preview and confirmation.

## Screens

The app has a light, a dark and a "match my system" theme, switched from the button in the top-right corner. The choice is remembered and applied before the window paints, so it never flashes the wrong colour. The title bar follows the theme on both macOS and Windows.

<p align="center">
  <img src="docs/screenshots/duplicates-light.png" alt="NEXUS in the light theme, listing three groups of identical files" width="48%">
  <img src="docs/screenshots/duplicates-dark.png" alt="NEXUS in the dark theme, listing the same three groups" width="48%">
</p>

<sub>Screenshots use made-up sample data.</sub>

## Install

**Beta testers: download here.** Both files are on the newest release, always under the same name:

| You have | Download | Direct link |
|---|---|---|
| **Windows 10 / 11** (64-bit) | `NEXUS-windows-x64-setup.exe` | [latest/download/NEXUS-windows-x64-setup.exe](https://github.com/momagdinayel/nexus/releases/latest/download/NEXUS-windows-x64-setup.exe) |
| **Mac with Apple silicon** (M1 or newer) | `NEXUS-macos-apple-silicon.dmg` | [latest/download/NEXUS-macos-apple-silicon.dmg](https://github.com/momagdinayel/nexus/releases/latest/download/NEXUS-macos-apple-silicon.dmg) |

All releases, with notes: [Releases page](https://github.com/momagdinayel/nexus/releases). Not sure which Mac you have? Apple menu → About This Mac: "Chip: Apple M…" means Apple silicon. Intel Macs are not supported yet.

> The repository is public, so these links work for anyone without signing in to GitHub.

**These builds are not code-signed**, so each system warns you the first time. That is expected for a beta, not a sign of a problem:

- **macOS:** open the `.dmg`, drag NEXUS to Applications. First launch: **right-click NEXUS → Open → Open** (a double-click only shows "can't be opened"). If macOS still refuses, run `xattr -dr com.apple.quarantine /Applications/NEXUS.app` in Terminal once.
- **Windows:** SmartScreen shows "Windows protected your PC". Choose **More info → Run anyway**. The installer installs for the current user only and needs no administrator rights. It downloads Microsoft's WebView2 runtime if your PC lacks it (most Windows 10/11 PCs already have it).

**Check your download (optional).** `SHA256SUMS.txt` on the release lists the expected checksum of each file. On macOS: `shasum -a 256 ~/Downloads/NEXUS-macos-apple-silicon.dmg`. On Windows (PowerShell): `Get-FileHash $HOME\Downloads\NEXUS-windows-x64-setup.exe`. The result must match the line in `SHA256SUMS.txt`.

**Uninstall.** macOS: drag NEXUS from Applications to the Bin. Windows: Settings → Apps → NEXUS → Uninstall. Your archive (`NEXUS_Archive`) and settings are left in place on purpose; delete them yourself if you want them gone (locations below).

The footer of the app shows the version and the exact commit it was built from, so you can always tell which build you are running.

**Maintainer: one-time setup for in-app updates.** Updates are signed with a key that is **not** in this repository. The public half is in `src-tauri/tauri.conf.json`; the private half must be stored once as the repository secret `TAURI_SIGNING_PRIVATE_KEY` (Settings → Secrets and variables → Actions, or `gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/nexus.key`). Keep a backup of that key file: without it no installed copy can ever be updated again, and the app would have to be reinstalled by hand. The build refuses to run without the secret. Each release must have its own version (for example `0.5.2-beta.2`), because the updater compares full versions; the tag must equal it exactly (`v0.5.2-beta.2`). A release now also carries `latest.json` and the signed update bundles.

**For the maintainer: publishing a new beta.** First set the same version in `src-tauri/tauri.conf.json`, `app/package.json` and the three `Cargo.toml` files (a test fails if they differ), push, and wait for CI to be green on that commit. Then Actions → **build-app** → Run workflow → type a tag such as `v0.5.1-beta.1`, or from a terminal `gh workflow run build-app.yml -f release_tag=v0.5.0-beta.1`. It builds both installers and publishes them to a release under the fixed names above. The tag must equal the version inside the app (`v` + the version); the publish step refuses anything else, because the update check compares the app's own version with the latest release. Leave the tag empty to only build (artifacts are kept for 14 days). If GitHub has no macOS machine free, the build job is cancelled with "not acquired by Runner": re-run the failed job.

## Using the app

1. **Add folder…** and choose one or more folders (for example Downloads).
2. **Scan.** A progress bar shows the phase and the work done; **Cancel** stops within about a megabyte of reading and keeps the hashes already computed, so the next scan resumes quickly.
3. Open **True duplicates**. Tick the copies to archive, or use **Choose which copy to keep** (oldest, shortest path, or the one inside a project) to tick the rest for you. Nothing is ticked until you apply a rule.
4. **Preview archive…**, check the list, then **Move**. The files go to your archive folder.
5. Changed your mind? **History → Undo**.

### Project Hub: what it does and does not do

- Branch and remote are read straight from the `.git` folder; no program is started to show them. A password or token inside a remote URL is hidden.
- **Open in…** works only on projects found by your last scan, and only through four fixed choices (VS Code, IntelliJ, Terminal, file manager). The interface cannot send a program name or options. The project path is passed as one argument, never through a shell.
- **Check changes** runs `git status` only when you click. It is read-only, ignores your global git settings, never asks for a password, does not look inside submodules or nested repositories, and is refused for a repository whose own settings could make git start other programs (hooks, file-system monitors, filters, `include` files). You are told why.
- Needs VS Code's `code` command, IntelliJ and Windows Terminal installed; if one is missing the app says so instead of doing nothing. On Windows, VS Code and IntelliJ must have been installed with "add to PATH".
- NEXUS never modifies a project.

### Home, search and the rest of the day-to-day tools

- **Home** shows, at a glance: free disk space (and the biggest folders when it is getting full), rules with files waiting, what changed since the last scan of the same folders (new large files, folders that grew, duplicate copies gained or lost), your **pinned** folders, files changed in the last 7 days, your most recently changed projects and the archive.
- **Pinned folders.** Pin the places you open every day (from Home, or **Pin** on a project card). A pin only ever opens a folder in your file manager. A pinned folder that was moved or unplugged shows as "missing".
- **Disk space.** The menu-bar / tray menu adds a line only when the disk is low (under 10% or 10 GB free) or almost full (under 5% or 2 GB). Nothing is shown while the disk is fine, and an unreadable disk is never reported as fine.
- **Ready-made rule packs.** In **Rules**: old installers, old screenshots, API collections, documents in Downloads, big old files, and a one-click **Downloads tidy-up**. Every pack is added **switched off**; you review the preview before anything can move, and adding a pack twice never overwrites your edits.
- **Compare versions.** In **Similar names**, *Compare the first two* shows size, dates and, for text files, a line-by-line difference. It never says which file is newer or correct. Files whose names look sensitive (`.env`, keys, passwords) are refused, so their lines are never put on screen.
- **Check for updates** (footer) compares your version with the newest release. If there is a newer one, **Install update** downloads it, checks its signature against the key built into the app, installs it and restarts NEXUS; **Open the download page** is the manual way. Nothing is checked or installed unless you press the button, and it refuses while a scan is running. (The first build with this button is v0.5.2-beta.1: earlier versions must be updated by hand once.)

### Newer tools (v0.3)

- **Restore one file.** In **History**, *Restore this file* puts back a single file of a batch and leaves the rest in the archive. Only a file the batch's journal recorded can be named, it never overwrites, and what is in the archive must still be a plain file of the recorded size.
- **Secret check (off by default, reads file text).** Look *inside* one project's text files for likely passwords, keys and tokens before you push. It is the only feature that reads file contents, so:
  - It stays off until you switch it on in **Rules → Settings**, and turning it on asks you to confirm in a separate system window that the page itself cannot click. In the terminal you must type the word `yes`; a script cannot switch it on.
  - You get the **file, the line number and the kind** ("AWS access key"). The matched text is never shown, stored or logged.
  - It reads only files from your last scan inside the one project, never follows links, skips binary, huge, minified and generated files, and can be cancelled. Add `nexus-ignore` to a line to mark it as intended.
  - It finds well-known formats (AWS, GitHub, Slack, Google, Stripe-style and Anthropic-style keys, private-key headers, JSON web tokens, passwords inside web addresses, `Authorization:` headers) and `password = ...` style lines, while skipping placeholders such as `${VAR}`, `changeme` or `process.env.X`. It is a hint, not a guarantee: it misses some secrets and can flag harmless text. It does not replace a dedicated tool such as gitleaks.
- **Similar pictures.** Each picture is shrunk and given a 64-bit perceptual fingerprint; pictures whose fingerprints differ in only a few bits look alike. Resized and re-compressed copies are grouped; a crop or a different shape is not. Pictures are decoded with hard limits (size, dimensions, memory) so a file that claims to be enormous is refused, results are remembered so a second run is fast, and it can be cancelled. HEIC and camera RAW photos cannot be opened yet; they are counted and reported as "not checked", never skipped silently.
- **Scan profiles and schedule.** Save the folders you scan as a named profile ("Work", "Downloads"), scan it in one click, and optionally re-scan it daily or weekly while NEXUS is running. A scheduled scan only reads. Its result is shown only when the window has nothing loaded, so it can never change what you are in the middle of reviewing.
- **Weekly summary (off by default).** At most one short notification a week (work that exists only on this computer, files waiting for your rules, a nearly full disk). Nothing is shown when there is nothing to say.

### Three more tools (v0.4)

- **Verify a copy.** Choose a folder and its copy (a USB drive, a server, a backup) and NEXUS compares every file by **content** (BLAKE3), not just name and size. It lists what is **missing** from the copy, what is **different**, and what is **only in the copy**. A file or folder it could not read is reported as "could not be checked" and makes the answer "incomplete", never "identical". Files inside `node_modules` and hidden folders are compared too, because a backup that silently skipped them is exactly what this should show. Operating-system litter (`.DS_Store`, `Thumbs.db`) is ignored. It only reads: nothing in either folder changes. It answers "does this copy match?", not "is it safe?", and it cannot see a backup that lives somewhere you did not choose.
- **Find archived** ("where did my file go?"). Type part of a name or folder and NEXUS searches its own undo records for everything it ever archived. Each result shows where the file was, where it is now, when and why it was archived, and a **Restore** button (restoring never overwrites a file already in the original place). If an archived copy was removed outside NEXUS it is still listed, marked as gone, so a loss is visible. It reads the records only and never opens your files.
- **Rebuildable folders.** `node_modules`, Rust and Maven `target`, Python virtual environments, Gradle caches and web `dist` / `.next` / `out` folders inside projects untouched for a long time (default 90 days, 50 MB), biggest first, with the command that makes each one again. A folder is listed **only when a project file next to it proves what it is** (`package.json` for `node_modules`, `Cargo.toml` or `pom.xml` for `target`, `pyvenv.cfg` inside a virtual environment, and so on): a folder that merely has that name is left alone. A project inside a Git repository counts as in use if anything in the repository changed, so a quiet package in a busy monorepo is not called idle. NEXUS only **lists** these; it never deletes or runs anything. Copy the command, and remove a folder yourself only if you are happy to run it again when you need the project.

### Two more tools, and Arabic (v0.5)

- **Tidy up.** Lists **empty folders**, **empty files** and **broken links** in the folders of your last scan. A folder counts as empty only when it holds nothing a person would call content (operating-system litter such as `.DS_Store` does not count, and is named); a chain of empty folders is one entry; a folder holding a link, a project's `.git` or `node_modules`, or a folder NEXUS could not read is never called empty; the folder you chose is never offered. A link is "broken" only when its target is **not found**: a target NEXUS merely cannot reach is left alone, and links are never followed. Files such as `.gitkeep` and `__init__.py`, which exist to be empty, are not listed. It only lists: removing anything is for your file manager.
- **Disk map.** A treemap of one scanned folder: each box is a folder or file, sized by everything inside it, biggest first. Click a folder to look inside, use the path above it to go back up; a list below says the same thing for keyboard and screen-reader use. It answers only from your last scan (nothing is read from the disk again, and a folder the scan did not cover cannot be asked about), shows at most 60 boxes and folds the rest into one "smaller entries" line, and changes nothing.
- **Arabic and right-to-left.** The whole interface is available in Arabic: the language button in the top corner switches between English and العربية (each is always written in itself), the choice is remembered, and the first start follows your system language. The layout mirrors; file paths, commands and sizes stay left-to-right inside Arabic sentences so they read correctly; counts use the right Arabic plural forms (one, two, few, many). Sentences written by NEXUS's own core (for example a reason on the "Only here?" screen) are translated too; a sentence that is not in the catalogue is shown exactly as it is, in English. A test fails the build if any text in the app has no Arabic. **The Arabic was written by an AI and has not been reviewed by a native speaker**: please say what reads wrong. Command-line output (`nexus ...`) stays in English.

### Everyday touches (v0.5.3)

- **Drag a folder onto the window** to add it to the list of folders to scan. Nothing is scanned until you press Scan; files dropped instead of folders are skipped and counted.
- **Export a report** from the History tab: duplicates, biggest files or biggest folders as CSV (opens in Excel; cells that could be read as formulas are neutralised), or a plain-text summary. You choose where it is saved; an existing file is never overwritten.
- **Scan history.** Each scan of the same folders is kept (the last 50) and compared with the one before: what grew, what is new, what was archived in between.
- **Remembers** the window size and position and the tab you were on.
- **Keyboard shortcuts.** Press `?` (or use the footer link) for the list.
- **What's new** is shown once after an update.
- **Update channel.** Settings lets you follow Stable only, or Stable and betas. When a beta is offered NEXUS says so and installing is your choice; nothing is ever installed on its own.

### More tools (v0.5.4)

- **Old big files.** A tab that lists big files nobody has changed for a long time (you set the size and the number of days). Tick some and they go through the normal archive preview: nothing is moved until you confirm, and everything can be undone. A file with no usable date is counted but never listed.
- **Almost the same names.** The similar-names tab also finds typo, case and punctuation copies (`quarterly_report.docx` / `quarterly_reprot.docx`). They are not byte-identical, so they are only ever suggestions.
- **Leave these folders alone.** Protect a folder on the Rules page: it is left out of scans and NEXUS never archives a file from it or moves one with a rule. Protecting can only make NEXUS do less.
- **Try a rule first.** "Try it" on a rule shows what it would move and what it skips, without saving, enabling or moving anything.
- **Check the archive.** Reads every archived file and reports any that are gone or changed since the last check (BLAKE3 fingerprints are stored under `.nexus-fingerprints` in the archive). It only reports; it never repairs or deletes.
- **Text size.** The "Aa" button in the header cycles normal, large and larger, and is remembered. (The light, dark and system theme button was already there.)
- **Settings file.** Save your rules, pinned and protected folders and update choice to one file, and load it on another computer. Loaded rules arrive switched off; the secret check and weekly summary are never carried over.
- **Portable mode.** Put an empty file named `nexus-portable.txt` next to the program and NEXUS keeps its settings and history in a `nexus-data` folder beside it, so they travel on a USB stick. The archive stays wherever you set it.
- **From the command line:** `nexus report [--kind summary|duplicates|large|folders]`, `nexus old`, `nexus check-archive`, `nexus protect list|add|remove`, `nexus settings export|import`.

### More from the command line

```bash
nexus search report ~/Code        # find files and projects by name
nexus recent ~/Code --days 3      # files changed lately (build output left out)
nexus hygiene ~/Code              # uncommitted / unpushed work in every Git project
nexus backup ~/Code               # which projects may exist only on this computer
nexus images ~/Pictures           # look-alike pictures (--distance 0 for identical only)
nexus leaks ~/Code/my-project     # secret check (off until you run: nexus settings secret-scan on)
nexus undo-file ~/NEXUS_Archive BATCH_ID /original/path/of/the/file
nexus verify ~/Documents /Volumes/Backup/Documents   # compare a folder with its copy (exit 0 only if identical)
nexus find budget                                    # where did my file go? (searches everything archived)
nexus rebuildable ~/Code --days 90 --min-mb 50       # node_modules / target / venv in idle projects (lists only)
nexus tidy ~/Documents                               # empty folders, empty files, broken links (lists only)
nexus disk-map ~/Documents --top 25                  # what takes the space, biggest first (--root to look inside a scanned folder)
```

`nexus leaks` exits with code 3 when it finds something, and `nexus verify` exits with code 1 when the copy does not match, so it can stop a script or a pre-push hook. Add `--json` to any of them for machine-readable output.
\n### Menu bar / system tray

NEXUS keeps running in the menu bar (macOS) or system tray (Windows) after you close the window. The menu shows how many files your rules would move, and has **Review and organize…**, **Open NEXUS** and **Quit NEXUS**. On a Mac the count appears next to the icon.

**Start NEXUS at login** is off by default; turn it on in the Rules tab. A second launch just brings the running app to the front.

## Auto-organize rules

A rule says: *files like this, directly in that folder, go there.* Example conditions: file types (`pdf, docx`), words in the name (`postman`), older than N days, at least N MB. You can build rules in the **Rules** tab with plain form fields, or edit the JSON file (Notepad's UTF-8 byte-order mark is accepted).

What keeps rules safe:

- A rule needs **at least one condition**, so "move everything" is impossible.
- Rules look only at files **directly inside** the watched folder, never in subfolders and never inside a software project.
- Hidden files (including Windows hidden/system attributes), cloud-only placeholders and symlinks are never touched.
- `watch` and `move_to` must be full paths (or start with `~/`); a relative folder is refused, because it would depend on where the program was started from.
- A name clash skips the file; nothing is overwritten or renamed.
- A misspelled field in the rules file is an **error**, not silently ignored, and a broken file is reported instead of being treated as "no rules".
- The example rules ship **switched off**.

Rules run only when you press **Preview** and then **Move** (or run the CLI equivalents). The watcher in the menu bar updates the "N files waiting" count by itself, but never moves anything.

## Command line

The `nexus` command shares the same core as the app.

```bash
nexus scan ~/Downloads                     # duplicates, similar names, projects, secret names
nexus dupes ~/Downloads                    # true duplicates only
nexus folders ~/Downloads                  # mirrored folders
nexus similar ~/Downloads                  # version / copy candidates
nexus projects ~/Code                      # discovered projects
nexus secrets ~/Downloads                  # suspicious file names (names only)

nexus archive --root ~/Downloads FILE...         # preview; moves nothing
nexus archive --root ~/Downloads --yes FILE...   # actually move
nexus batches ~/NEXUS_Archive                    # list batches
nexus undo ~/NEXUS_Archive BATCH_ID              # restore a batch

nexus rules init                           # write a starter rules file (all rules OFF)
nexus rules list
nexus rules preview                        # what would move; moves nothing
nexus rules apply --yes                    # move it (undoable)
```

Add `--json` to any scanning command for machine-readable output. A progress line is drawn only on an interactive terminal; **Ctrl-C** cancels cleanly (a second Ctrl-C exits at once).

Every command that could move files refuses to run without an explicit `--yes`, and the default is a preview.

## Where NEXUS keeps things

| What | macOS | Windows |
|---|---|---|
| Archive (moved files + undo journals) | `~/NEXUS_Archive` | `%USERPROFILE%\NEXUS_Archive` |
| Hash cache (speeds up re-scans) | `~/Library/Application Support/nexus/cache.db` | `%LOCALAPPDATA%\nexus\cache.db` |
| Settings, profiles | `~/Library/Application Support/nexus/settings.json`, `profiles.json` | `%LOCALAPPDATA%\nexus\settings.json`, `profiles.json` |
| Pins | `~/Library/Application Support/nexus/pins.json` | `%LOCALAPPDATA%\nexus\pins.json` |
| Last-scan records (for "what changed") | `~/Library/Application Support/nexus/snapshots/` | `%LOCALAPPDATA%\nexus\snapshots\` |
| Your rules | `~/Library/Application Support/nexus/rules.json` | `%LOCALAPPDATA%\nexus\rules.json` |
| Theme choice | stored in the app window's local storage | same |

Deleting the cache is always safe; it is rebuilt on the next scan. The archive folder is yours to browse: moved files keep their folder structure under a per-batch folder.

## Platform notes

**macOS** — Apple Silicon build. First launch needs the unsigned-app steps above. The menu-bar icon is a black "template" image that adapts to light and dark menu bars. iCloud Drive files that are not downloaded appear as hidden `.name.icloud` stubs; NEXUS skips them.

**Windows** — Per-user installer. Long paths (over 260 characters) are handled. Paths are shown as `C:\Users\You\...` (never the `\\?\` form) and as `~\...` under your home folder. OneDrive "files on demand" placeholders are skipped. `AppData`, the Recycle Bin and `System Volume Information` are not scanned. The tray icon is the coloured logo, because a black icon would disappear on a dark taskbar. **Reveal** opens File Explorer with the file selected.

The automated tests (including the Project Hub's command lists for all three systems, and checks that a hostile repository configuration cannot start a program) run in CI on macOS, Windows and Linux (the Windows-only tests cover long paths, a file locked by another program, and hidden/system attributes). CI proves the logic and that the app builds, **not** that the window looks right on a real Windows PC, which is still untested by a person.

## Build from source

You need [Rust](https://rustup.rs) (stable) and [Node.js](https://nodejs.org) 22+. On Windows you also need the Visual Studio C++ build tools; on macOS the Xcode command-line tools.

```bash
git clone https://github.com/momagdinayel/nexus.git
cd nexus

# Core + CLI
cargo build --release -p nexus-cli          # binary: target/release/nexus

# Desktop app
cd app && npm ci && cd ..
./app/node_modules/.bin/tauri build         # bundle in target/release/bundle/
# During development:  ./app/node_modules/.bin/tauri dev

# Tests
cargo test --workspace
(cd app && npm test)
```

## How it works

```text
nexus/
├── crates/
│   ├── nexus-core/     Rust library: scanner, duplicates, folders, rules, archive/undo,
│   │                   monitor, platform layer (the only place that knows about the OS)
│   └── nexus-cli/      the `nexus` command
├── src-tauri/          desktop shell (Tauri 2). `src/main.rs` only builds the app; the rest is
│                       split by job: `commands/` (what the window can ask for, grouped:
│                       scan, archive, rules, search, pins, settings, checks, profiles, info),
│                       `state.rs` (shared state and the busy-slot guards), `paths.rs`,
│                       `tray.rs`, `theme.rs`, `scheduler.rs`; tests are in `tests.rs`
├── app/                the interface (React + TypeScript + Vite). In `app/src/`, each screen group has
│                       its drawing file and a plain-logic file with its own tests:
│                       `HomeTab`/`home.ts`, `MoreTabs`/`everyday.ts` (search, pins, hygiene, compare),
│                       `ChecksTabs`/`checks.ts` (backup, pictures, secrets, settings, profiles),
│                       `FileToolsTabs`/`fileTools.ts` (verify, find archived, rebuildable),
│                       `SpaceToolsTabs`/`spaceTools.ts` (tidy-up, disk map); `i18n.tsx` + `lang/ar.ts` are the languages
└── .github/workflows/  CI (macOS, Windows, Linux) and the on-demand installer build
```

- **Scanning** walks the chosen folders in parallel, skipping dependency and system folders (`node_modules`, `.git`, `target`, `Library`, `AppData`, ...).
- **Duplicates** use three stages: group by size, then a hash of the first 64 KiB, then a full BLAKE3 hash only for the survivors. Hashing runs in parallel.
- **The cache** (SQLite) stores hashes keyed by path, size and modified time, so a second scan only hashes files that changed.
- **Archive and undo** record every move in a journal *before* it happens, so a crash never loses track of a file.
- **The monitor** watches only the folders your enabled rules point at (non-recursive), merges bursts of changes into one check, re-checks on a slow timer so age-based rules keep working, and ignores its own cache writes.

Performance on the author's machine: a cold scan of about 60,000 files (1.4 GB) takes roughly 3.5 seconds, and a repeat scan hashes almost nothing. Your numbers will vary with your disk.

## Roadmap and ideas

None of the following is built or promised. They are directions being considered, roughly in the order they seem most useful.

**Next candidates**
- A real **Windows pass**: run the installer on a physical PC and fix whatever differs from the CI machine.
- **Intel Mac** installer and a universal `.dmg`.
- **Code signing and notarization**, so installs stop showing warnings.

**Further out**
- Optional rules that run on their own for a *specific* rule you trust (today everything needs your confirmation).
- Searching *inside* files for words (today search is by name only; the secret check looks only for secrets).
- Translations, starting with Arabic and right-to-left layout.
- Installing updates in the background (the app installs one only when you press **Install update**, never by itself).

**Deliberately not planned for now**
- Deleting files. NEXUS moves; you decide what to empty.
- Cloud sync or accounts.
- Sending file names or contents to any AI service. Connections to work email or chat are on hold until there is a clear, written policy allowing them.

Ideas and bug reports are welcome as GitHub issues.

## Known limitations

- Early software: the author's own Mac is the only environment used for long periods so far.
- Installers are unsigned, and the macOS one is Apple Silicon only.
- Portable mode keeps settings and history next to the program, but not the archive, and it needs that folder to be writable; if it is not, NEXUS falls back to the normal location.
- The archive check can only compare against what it recorded the first time it saw a file: damage that happened before that first check cannot be detected.
- Sensitive-name detection is by file name only. It will miss secrets in ordinary file names and flag harmless ones.
- Duplicate-folder detection compares whole files, so a folder that is mostly but not entirely a copy is reported with its match percentage.
- The "keep the oldest copy" rule trusts file modified times, which copying can reset. When dates tie or are unknown, NEXUS leaves the choice to you.
- File dates and the menu-bar count rely on operating-system file events, which can be delayed on network drives.
- The app has no accessibility audit beyond contrast checks and keyboard focus styling; screen-reader support is untested.
- **Check for updates** looks at the public releases page, so it needs an internet connection; with none it says it could not check and nothing else is affected.
- Pictures: HEIC and camera RAW photos cannot be opened yet and are reported as not checked. Matching is by look, so two different photos of the same place can occasionally group; always look first.
- The secret check cannot see secrets in binary files, very large or minified files, or in unusual formats.
- Scheduled scans and the weekly summary run only while NEXUS is open or in the menu bar / tray.
- Quick search, recent files and compare answer from your **last scan**; a file created or moved afterwards appears after the next scan.
- "Unpushed commits" compares with the branch's configured upstream as last fetched; it does not contact the remote, so it can be out of date until you fetch.
- The Git check refuses a repository whose own settings could make git run other programs (hooks, file-system monitors, filters, `include` files) and tells you so; check those in a terminal.

## What was checked, and what was not

Checked by automated tests (and by deliberately breaking each safeguard to confirm a test fails): moves that fail halfway, a corrupted copy, a file held open by another program, a folder that cannot be read, cloud placeholders, paths over 260 characters, `\\?\` path spellings, Windows home-folder detection, the Match-system theme logic, and the menu-bar watcher.

Bugs found and fixed in the latest passes (each with a test that fails without the fix): a file moved to another drive could lose what was typed into it during the move (the copy was checked before the original, so a write landing in between was deleted with the original); saving rules, pins or journals from two places at once failing (925 of 1,440 racing saves); two archives started in the same instant could share a batch id, so one batch's undo record was erased (13 of 250 racing runs); a git worktree or submodule shown as "not under Git"; a rule's "at least N MB" wrapping around to 0 for huge numbers and matching every file; "restore whole batch" trusting a damaged undo journal; a group of 100,000+ identical files crashing the keep rules and freezing the window; the update check telling every user to update to the build they already had; `--json` ignored by three CLI commands; the restore message blaming the wrong cause.

New in v0.5 and checked the same way: the tidy-up list against folders that only look empty (links, `.git`, unreadable folders, litter), the treemap against 2,000 random inputs (it found a box of infinite size when one entry is a billion times another, now guarded), and the Arabic screens by drawing every screen in both languages at six window sizes and checking direction, overflow, leftover English, and that a path inside an Arabic sentence keeps its order. **None of these screens has been clicked through in the real desktop window.**\n\nNew in v0.4 and checked the same way (each safeguard was broken on purpose to see a test fail): verify-a-copy against missing, changed, extra and unreadable files, case-insensitive drives, links and cancelling; the archive search against damaged and enormous journals; the rebuildable list against folders that only have the right name. The interface for all three was checked in a browser with mock data, with hostile replies, at several window sizes and with 20,000 rows. **These three screens have not been clicked through in the real desktop window.**\n\nAlso checked in the latest passes (each by breaking the safeguard on purpose to see a test fail): a 118,000-file folder tree (full scan 3.8 s, 0.6 s with the cache warm; archiving and undoing 3,000 files), result lists of up to 50,000 groups / 30,000 projects in the interface (every tab stays under about 2,500 page elements), corrupted cache / settings / rules files, a damaged undo journal pointing at a folder, version names such as `report (copy)` and `report [v2]`, and the Rust and JavaScript dependencies against the public advisory databases (`cargo audit`, `npm audit`).

Accessibility check: `app/qa/a11y.mjs` runs axe-core over every screen in English and Arabic, light and dark, plus a keyboard pass (every Tab stop visible, ringed and named). It found and fixed: the Search button's name did not contain its visible text, heading levels skipped from h1 to h3, the folder list sat outside any landmark, the disk map used a list role on buttons, and one low-contrast size label. Run it with `npm run build && npm run qa:a11y` in `app/` (needs Playwright; not part of CI). It is automated checking only, not a screen-reader session.

New in v0.5.1 (reliability and safety): a worker that crashes while holding an internal lock no longer makes every later action fail (the locks recover, and a test breaks one on purpose); the "a scan is running" marker is now released on every exit path, even when a check fails or crashes, instead of being cleared by hand; the archive commands now accept only folders that belong to your last scan, so the window cannot widen what NEXUS may move (a test sends `/` and a parent folder and nothing moves); a randomised test proves that archiving and undoing never changes a file outside the chosen folders; `serde_json` was updated for three newly published advisories. The interface files were renamed from the order they were added (`Tools3/4/5`, `v2`–`v5`) to what they hold (`ChecksTabs`, `FileToolsTabs`, `SpaceToolsTabs`, `checks`, `fileTools`, `spaceTools`, `everyday`); nothing else changed. The core's single 7,600-line test file is now 15 files by feature in `crates/nexus-core/tests/` (archive and undo, scanning, git and projects, rules and profiles, secrets, images, duplicates, and so on) with the shared helpers in `tests/common/`; the same 349 tests exist before and after, by name. The desktop shell's single 3,300-line `main.rs` is now split into 14 small files by job (no behaviour change: every test passes unchanged, and the test that every command is registered now reads all of them and fails if a file is left out of its list). A hand-edited or damaged undo record can no longer aim a restore at a file that was never archived, or at a relative or `..` path (the archived copy must lie inside the archive folder, except for a batch made by your own auto-organize rules). The secret check was tried on 24 realistic files (`.env`, YAML, Terraform, Docker, `.npmrc`, `.git-credentials`, private keys of every common type, notebooks, Windows line endings) and 12 look-alike files that must stay quiet: it missed new-style OpenAI keys (`sk-proj-…`), now fixed. One known noisy case: a translation file line like `"confirmPassword": "Confirm password"` is still reported, on purpose, because a real passphrase can look the same. The automatic checks now also verify code formatting (`cargo fmt`), run `cargo audit` and `npm audit` on every push, and run the app's tests on Linux as well.

Known gaps:
- Hard-link detection works on macOS and Linux. On Windows hard-linked names are still counted separately, which can only make the "can be freed" figure higher than the truth, never lose a file.
- A very large result (thousands of groups) is drawn 100 at a time; this was measured: with 5,000 groups, switching tabs took about 26 seconds before and about 70 ms after.
- The Windows installer has been run on a real PC by the maintainer (it installs and works). The newest screens (v0.4 and v0.5) have not been clicked through on Windows in detail.
- On Linux a file name that is not valid text is skipped and reported; macOS and Windows cannot produce such names.
- Moving a file to another drive copies it and removes the original only after the copy is proven identical. If the machine loses power in the middle, you can end up with both copies (never with neither); the undo journal is written before the move, so nothing is forgotten.
- The tray / menu-bar item is optional: if the system refuses it, the app still opens, and closing the window then quits instead of hiding.

## License

No license has been chosen yet, so by default all rights are reserved. If you want to use or contribute to NEXUS, open an issue first.
