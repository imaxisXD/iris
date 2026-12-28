<img src="docs/images/hero.jpg" alt="Iris. Fix your grammar, keep your voice. Grammar and tone where you write, on Mac and Windows. Your text stays on your computer.">

**Iris fixes your grammar and changes your tone right where you write: chat, email, notes, your browser.** Press its keys in a text box, read what Iris would change, and press **Replace**. It runs on your own computer, so your messages never go to a server.

<a href="https://github.com/imaxisXD/iris/releases/latest/download/Iris.dmg"><img src="docs/images/download.png" width="400" alt="Download Iris for Mac: Apple Silicon, macOS 15 or later."></a>
<a href="https://github.com/imaxisXD/iris/releases/latest/download/Iris-Setup-x64.exe"><img src="docs/images/download-windows.png" width="400" alt="Download Iris for Windows: free beta, Windows 10 or 11."></a>

<p align="center"><img src="docs/images/demo.gif" width="880" alt="A flower grows beside a chat box and a paper panel unrolls with four fixes marked in pink. One of them is undone, so “loooove” stays the way it was typed. Replace is pressed, the message in the box is corrected, and a small note says how to undo it."></p>

| | Mac | Windows |
|---|---|---|
| **Check your text** | <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>G</kbd> | <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>G</kbd> |
| **Quick Fix**, without the panel | left <kbd>⌃</kbd> twice | left <kbd>Ctrl</kbd> twice |

You can change both in **Settings › Shortcuts**, which also has a practice box to try them in.

## Why Iris

- **Private by design.** The model runs on your computer. Your text is never sent anywhere: no account, no cloud, no tracking. Once the model is downloaded, Iris works offline.
- **Works where you write.** Iris reads the text box you're in through your computer's accessibility features, so there's no plug-in to add and nothing to paste into a chatbot.
- **Fixes, not rewrites.** Fix corrects grammar and spelling and leaves your words, your style and your casual "hey" alone. If there's nothing to fix, it says so.
- **Trained for the job.** Iris's own models learned Fix and the tones from [about 10,000 examples](https://huggingface.co/ImAXISOG/iris-gemma-4-e4b-it-mlx#how-it-was-made).
- **Your words stay yours.** @mentions, #channels, :emoji:, links, email addresses, code, and the names and terms you add are set aside before the model sees your text and put back afterwards. If an answer loses one, Iris keeps your text instead. If Fix changes a number or a person's name, yours goes back in.
- **See every change.** Each fix is marked like an editor would: removed words struck through, new words in pink. In the panel, nothing is replaced until you say so.
- **Fast.** On an M5 Pro Mac, Best quality takes [about 0.3 seconds](https://huggingface.co/ImAXISOG/iris-gemma-4-e4b-it-mlx#memory-and-speed) for a typical answer. Windows PCs without a graphics card take longer: in a test on Windows 11 with four processor cores, a typical fix with the Fast model took [about 1.8 seconds](https://huggingface.co/ImAXISOG/iris-qwen-3.5-2b-gguf#memory-and-speed).
- **Free and open source**, under the [GNU GPLv3](LICENSE) license.

## What it does

### Fix, or change the tone

<img src="docs/images/fix.png" alt="The Iris panel on Fix: small corrections marked in pink, the old words crossed out in blue pencil, and a Replace button.">

Press <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>G</kbd> (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>G</kbd> on Windows) in a text box, or select some of the text first. The panel opens on **Fix**. Press <kbd>Tab</kbd> for the next tone, or a number key to jump to one:

<img src="docs/images/tone.png" alt="The Iris panel on Professional: the same message rewritten in a professional tone, the old words crossed out in blue pencil and the new ones in pink.">

**Professional**, **Friendly**, **Shorter** and **Clearer** are built in, **Funny** is one click away in Settings, and you can add your own ("Customer update: polite, says what happens next").

<kbd>Return</kbd> (<kbd>Enter</kbd>) replaces your text, and <kbd>Esc</kbd> closes the panel without changing anything. <kbd>R</kbd> tries again. Every one of these keys but <kbd>Esc</kbd> and the numbers can be changed in **Settings › Shortcuts**. Changed your mind after replacing? Undo it in your app with <kbd>⌘</kbd> <kbd>Z</kbd> (<kbd>Ctrl</kbd> <kbd>Z</kbd>). Where Iris can't type into the box, it gives you the result to copy instead.

### Quick Fix, without the panel

<img src="docs/images/quick-fix.png" width="380" alt="A small paper note: fixed 4 words, undo with Command Z.">

Tap the left <kbd>⌃</kbd> (<kbd>Ctrl</kbd>) key twice to fix the text box you're in and replace the text straight away. When a fix changes a lot, translates your text, or can't be put back into the box, the panel opens so you can look first. If the text has changed before the fix is ready, Iris leaves it alone.

### Words Iris never changes

<img src="docs/images/words.jpg" width="640" alt="Settings, Words to never change: Northwind, OKR, Kubernetes and ACME-2041 in a list, with a box to add more.">

Add product names, people's names, part numbers and jargon once, and Iris keeps them exactly as written. If you put a word back right after Iris changed it, Iris asks whether to leave that word alone from now on.

### Make it yours

<img src="docs/images/tones.jpg" width="640" alt="Settings, Tones: the tones in order with checkboxes, a form to add a tone, and Your style.">

- **Your style**, in your own words ("never use exclamation marks", "sign off with -A"), for every tone. Fix only corrects mistakes.
- **A starting tone per app**, for example Professional in your email app.
- **Turned off in apps** where Iris should never read text. Common password managers are on the list from the start, and Iris doesn't read password boxes in any app.
- **Your own shortcuts**: a key combination, or one key tapped twice or held.
- **Writing in Hindi or Hinglish?** Fix translates it to English and shows you what you wrote as well.

### Choose your model, and where it's kept

<img src="docs/images/model.jpg" width="640" alt="Settings, Model and memory on a Mac: Best quality, Fast and Tiny, each with its size, the memory it needs, and dots for English, Hindi and speed. Below, where the model is kept, with a Change button.">

There are three models, and Iris recommends one that suits your computer. You can switch at any time in **Settings › Model & memory**.

| | Suits | Mac: disk, memory | Windows: disk, memory |
|---|---|---|---|
| **Best quality** | 16 GB of memory or more, and the best results in Hindi | 4.8 GB, 3.7 GB | 4.6 GB, 5.5 GB |
| **Fast** | 8 GB of memory | 1.2 GB, 1.6 GB | 1.4 GB, 1.6 GB |
| **Tiny** | Windows PCs with 4 GB, or using the least memory | 502 MB, 1.0 GB | 518 MB, 0.9 GB |

Short on space? Keep the model in a folder on another drive. Iris moves it there without downloading it again, and moves it back when you ask. If that drive isn't connected, Iris tells you, and carries on once it is.

### Stays out of the way

<img src="docs/images/menu.jpg" width="300" alt="The Iris menu: a printed blue sky with the word Ready and a flower, then Check text, Quick Fix, Free model memory, Settings, Check for Updates and Quit Iris.">

Iris lives in your menu bar on a Mac, and by the clock on Windows. Click its flower to see what it's doing. When you haven't used it for 30 minutes, Iris frees the model's memory by itself. You can change how long it waits.

## Requirements

**Mac**

- Apple Silicon (M1 or later) and macOS 15 or later.
- 8 GB of memory runs the Fast model. Iris recommends Best quality from 16 GB.
- 0.5 to 5 GB of disk space, depending on the model.

**Windows (beta)**

- Windows 10 (version 1809 or later) or Windows 11. PCs with an Arm processor need Windows 11.
- 4 GB of memory runs the Tiny model. Iris recommends Fast on most PCs with more.
- 0.5 to 5 GB of disk space, depending on the model.
- No graphics card needed. If yours supports Vulkan, Iris can use it to answer faster.

The model is downloaded once, from Hugging Face, during setup.

## Install on a Mac

1. **[Download Iris for Mac](https://github.com/imaxisXD/iris/releases/latest/download/Iris.dmg)** and open it. A window opens with Iris in it.
2. In that window, drag **Iris** onto the **Applications** folder.
3. Open it. The first time, macOS asks you to confirm it:

<img src="docs/images/open-anyway.jpg" alt="Three drawn steps. One: macOS says Iris was not opened, click Done. Two: in System Settings, Privacy and Security, scroll down to Security and click Open Anyway. Three: confirm, once.">

4. Iris opens its setup, in three steps: allow it to read the text box you're typing in, download the model, and try it on a practice sentence.

<img src="docs/images/setup.jpg" width="640" alt="Iris setup on a Mac, step 1 of 3: Let Iris in, with an Open System Settings button and a picture of the switch to turn on. The next steps are Get the model and Try it.">

**Why does macOS ask?** Apple charges a yearly fee to vouch for apps, which this project doesn't pay. Every release is signed with the same certificate instead, so macOS treats an update as the same app and keeps the permission you gave Iris. The source is all here if you'd rather check it, or build it yourself.

**To remove Iris:** delete each model you downloaded in **Settings › Model & memory** and what Iris did in **Settings › Privacy**, quit Iris from its menu, and move it from Applications to the Trash.

<details>
<summary>If something goes wrong on a Mac</summary>

- **There's no Open Anyway button**: open Iris once first, then look again in System Settings › Privacy & Security, under Security.
- **Setup says "the switch is on, but I can't see it"**: macOS is holding on to an old permission. In System Settings › Privacy & Security › Accessibility, select Iris and press **−**, press **+** and choose Iris in Applications, then quit and reopen Iris. On macOS 27.3 and later the list is called System & App Protection Override.
- **"Not allowed in here"** (macOS 27.3 and later): Iris is allowed in some apps, but not this one. Press Open System Settings in the message and follow the note beside it. If your Mac asks every day, change the app from Ask First to Always there.
- **On a company-managed Mac**, check with IT first: it may block apps from outside the App Store, or Accessibility.

</details>

## Install on Windows

1. **[Download Iris for Windows](https://github.com/imaxisXD/iris/releases/latest/download/Iris-Setup-x64.exe)**. If your PC has an Arm processor, get [the Arm version](https://github.com/imaxisXD/iris/releases/latest/download/Iris-Setup-arm64.exe) instead.
2. Open it and press **Install**. To put Iris in another folder or on another drive, press **Browse** first. It installs for you only, and doesn't need an administrator.
3. Iris opens its setup, in two steps: download the model, and try it on a practice sentence.

**The installer isn't signed with a publisher certificate**, so Windows can't tell you who made it. Download it only from this page or the [releases page](https://github.com/imaxisXD/iris/releases/latest).

**To remove Iris:** uninstall it from Windows Settings like any other app. It asks whether to delete the model too. Your Iris settings stay, in case you come back. The list of what Iris did goes with it.

## If Iris won't open

[Tell us on GitHub](https://github.com/imaxisXD/iris/issues/new/choose) which version you have, your system, and what you see. You can add the list of what Iris did last. It's a text file without any of your writing, but read it before you share it, because GitHub is public:

- **Mac:** `~/Library/Logs/Iris/record.log`. In Finder, choose **Go › Go to Folder…** and paste that.
- **Windows:** `%LOCALAPPDATA%\Iris\record.log`. Press **Windows+R** and paste that.

## Updates

Iris looks for a new version on GitHub when it starts and about once an hour while it's open, and tells you when there is one. Choose **Get the new Iris…** in its menu, then **Update & reopen**: Iris downloads the update, checks that it's genuine, installs it and opens again. Your settings, words and model stay.

For important fixes, Iris downloads the update ahead of time, so it's ready when you are. If your version has a serious problem, Iris can ask you to update before it checks more text.

You can turn automatic checks off in **Settings › Updates** and use **Check for Updates…** when you like.

## Privacy

- **Your text stays on your computer.** Iris reads the text box you're in when you ask it to, and the model runs locally. After you replace text, Iris watches that box for up to 25 seconds, only to notice if you put a word back.
- **Iris goes online for three things:** the model, from huggingface.co, and with Fast and Tiny a small extra file that makes Fix better; a small signed file on GitHub that says which version is newest; and the new version itself. Your text is never part of any of them, and the version check doesn't send a user ID or say which Iris you have.
- **Accessibility**, on a Mac, is the permission that lets Iris read the box you're in, paste the fix back and notice its double tap. Windows doesn't ask for one.
- **Key presses:** to notice a double tap, Iris is told when keys are pressed. It never records what you type.
- **Your clipboard** is borrowed for a moment to paste the fix, marked so that clipboard managers and Windows clipboard history can skip it, and put back afterwards. In apps that don't share their text, Iris borrows it the same way to copy what you've selected.
- **One copy Iris can't mark:** to keep your bold text and links, Replace first has the app copy your draft. The app makes that copy, not Iris, and it's usually gone within a few hundredths of a second. A clipboard manager or Windows clipboard history could still save it.
- **What Iris did, for 7 days:** Iris keeps a list on your computer of what it did, such as “Fix took 2 seconds” or “couldn't read in Teams”, so you can report a problem. It never has your text, Iris's answer, or the name of a file or a person. An app is named only when reading or replacing failed in it. **Settings › Privacy › Delete** clears it.
- **Nothing is sent by itself.** No analytics, no automatic crash reports, no account. When you report a problem, you see the whole report first. **Open on GitHub** puts it on GitHub's page, and it's public only once you submit it there.

## Known limits

- **English only.** Hindi and Hinglish are translated to English. Iris isn't trained for other languages.
- **Some apps lose formatting.** Replace keeps bold text, links and lists where the app lets it, and pastes plain text where it doesn't. In Firefox, a box with a list in it goes back as plain text. A live @mention in Slack can turn into plain text.
- **Some code can slip through.** Iris spots most code you paste, but not all of it. Backticks around it make sure.
- **About 1,000 words at once.** For longer text, select a part first.
- **Made for QWERTY on a Mac.** Replace presses ⌘A, ⌘C and ⌘V by where they sit on a QWERTY keyboard. In layouts such as AZERTY, those places can be other letters.
- **Windows is a beta.**

## For developers

Iris is two programs in one app. Its interface is written in Rust with [GPUI](https://www.gpui.rs) (`gpui/`): the panel, the menu, setup, Settings and every message, the shortcuts, reading and pasting text. The model runs in a small Swift helper beside it (`gpui/brain`), which wraps the Swift engines and rewriter below. The two talk in lines of JSON.

| Part | What it does |
|---|---|
| `gpui/src/` | The app on both systems: the panel, menu, setup and Settings (`store.rs`, `tones.rs`, `keys.rs`, `settings.rs`, `pages/`), reading the text box and pasting into it (`textbridge.rs` through Accessibility on a Mac, `textbridge_win.rs` through UI Automation on Windows, `paste.rs`), and signed updates (`update_*.rs`). |
| `gpui/src/place.rs`, `model_move.rs`, `live_place.rs` | Where the model is kept: the rules for a chosen folder, moving the model so that it's always whole in one place, and drives coming and going. |
| `Sources/IrisCore` | `Protector` swaps @mentions, links, code and your words for placeholders before the model sees the text, and refuses an answer that dropped one. `Rewriter` is the one pipeline for Fix and every tone: protect, generate, restore, check, with a time limit on each attempt. |
| `Sources/IrisEngine` | Runs the models on a Mac with MLX: one shared load, a prepared prompt per tone, unloading when idle or when memory runs low, and a second small model that speeds up Best quality. |
| `Sources/IrisLlama` | Runs the models on Windows with llama.cpp, on the processor or a Vulkan graphics card. |
| `gpui/windows/` | The Windows build scripts and installer. |

<details>
<summary>Build it from source</summary>

On a Mac, you need the full **Xcode** app (26.4 or later), not just the Command Line Tools, **Rust** (from [rustup.rs](https://rustup.rs)) and **OpenSSL** (from [Homebrew](https://brew.sh); the one that comes with macOS can't make the signing certificate).

```bash
git clone https://github.com/imaxisXD/iris.git
cd iris
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
sudo xcodebuild -license accept && sudo xcodebuild -runFirstLaunch
xcodebuild -downloadComponent MetalToolchain   # compiles MLX's shaders
curl https://sh.rustup.rs -sSf | sh            # Rust, for Iris's interface
brew install openssl                           # for the next step
scripts/make-signing-cert.sh                   # a signing identity for this Mac
scripts/update.sh --local                      # builds Iris and installs it in /Applications
```

The first build compiles MLX and the interface and takes several minutes. A copy built this way updates itself from the checkout: **Check for Updates…** fetches, rebuilds and reopens Iris.

The signing step gives your builds a stable identity, so the Accessibility permission survives updates. macOS lists that certificate as not trusted, which is expected for one only your Mac uses.

- **"tool 'xcodebuild' requires Xcode"**: run the `xcode-select` line.
- **"You have not agreed to the Xcode license agreements"**: run the `xcodebuild -license` line.
- **"cannot execute tool 'metal' due to missing Metal Toolchain"**: run the `MetalToolchain` line.
- **"cargo: command not found"**: run the Rust line, then open a new Terminal window.
- **"unknown option '-legacy'"**: run the `brew install openssl` line, open a new Terminal window, then run the signing step again.

</details>

```bash
(cd gpui && cargo test)                                   # interface, settings, tones, shortcuts and update rules
(cd gpui && cargo check --no-default-features)            # the release build, without snapshot tooling
swift test                                                # engine, rewriter and protector rules
scripts/build-app.sh                                      # build build/Iris.app without installing it
gpui/scripts/build-app.sh                                 # a development copy (Iris GPUI, on ⌃⌥I) beside the installed Iris
(cd gpui && cargo run -- --snap <dir>)                    # draw all 44 panel states as pictures
```

Build through the scripts rather than `swift build` or `cargo build` alone: only Xcode's build system compiles MLX's Metal shaders, and the app needs its helper beside it. The look follows a risograph zine: printed paper, pen lines, a pink plate printed off register, brush lettering.

## Credits

- Named after the iris that grows beside your text when you call it.
- **Models:** Best quality is trained from Google's [Gemma 4](https://ai.google.dev/gemma), and Fast and Tiny from Alibaba's [Qwen 3.5](https://huggingface.co/Qwen/Qwen3.5-2B), all under the Apache License 2.0 ([Gemma 4 license](https://ai.google.dev/gemma/docs/gemma_4_license), [Qwen license](https://huggingface.co/Qwen/Qwen3.5-2B/blob/main/LICENSE)). Iris's versions are [on Hugging Face](https://huggingface.co/ImAXISOG).
- **Engines:** [MLX](https://github.com/ml-explore/mlx-swift) and [MLX Swift LM](https://github.com/ml-explore/mlx-swift-lm) by Apple, and [llama.cpp](https://github.com/ggml-org/llama.cpp).
- **Interface:** [GPUI](https://www.gpui.rs) by Zed.
- **Fonts:** Martian Mono, Caveat Brush, Rubik Doodle Shadow, Knewave, Londrina Solid, Mansalva, Nothing You Could Do and Herr Von Muellerhoff, under the SIL Open Font License, and Rock Salt, under the Apache License 2.0. Their licenses are in `Sources/Iris/Resources/Fonts`.
- The [`tactile-design`](https://github.com/kosta4a/tactile-design) design rules, MIT licensed.

## Contributing

Iris is maintained independently with limited review time, so small, focused bug fixes are the most likely to be merged. New features need a [Discussion in Ideas](https://github.com/imaxisXD/iris/discussions/categories/ideas) first.

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Report a bug from Iris itself: **Settings › Report a bug** fills in what we need and shows you all of it before you send it. If Iris doesn't open, use [GitHub Issues](https://github.com/imaxisXD/iris/issues/new/choose) and see [If Iris won't open](#if-iris-wont-open). Please report security/privacy issues privately via [SECURITY.md](SECURITY.md).

## Support & contact

Iris is built independently and kept free and open source. If it saves you time every day, you can support its development:

- **Sponsor:** [Buy Me a Coffee](https://buymeacoffee.com/sunny73508i) · [GitHub Sponsors](https://github.com/sponsors/imaxisXD)
- **Commercial licensing & sponsorships:** [sunny735084@gmail.com](mailto:sunny735084@gmail.com)
- **Connect:** [GitHub](https://github.com/imaxisXD) · [X](https://x.com/abhishk_084) · [LinkedIn](https://www.linkedin.com/in/abhishek-ichi/)

## License

Copyright © 2026 [Abhishek](https://github.com/imaxisXD).

Iris's source code is licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-only`). See [NOTICE](NOTICE) and the [license transition announcement](https://github.com/imaxisXD/iris/discussions/5) for details.

- **Brand & trademarks:** The GPLv3 license covers the source code only. The **Iris** name, flower mark, wordmark, artwork, and official signed builds belong to Abhishek — see [TRADEMARK.md](TRADEMARK.md).
- **Contributing:** Bug reports, ideas, and pull requests are welcome under the contributor terms in [CONTRIBUTING.md](CONTRIBUTING.md).
- **Commercial / team licensing:** Need commercial terms, custom builds, or sponsorship info? Email [sunny735084@gmail.com](mailto:sunny735084@gmail.com).
