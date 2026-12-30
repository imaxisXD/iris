<!--
What's new in each version of Iris, shown in Settings › Updates as an issue of the Iris zine.
Rules for adding to it (open issue or new one, the version, the wording): CHANGELOG-RULES.md.
Newest version first. Write for the person using Iris, not for us: what they get, in their words.

# <version> · <the issue's title>
date: <YYYY-MM-DD>

## <a headline change>
<one line on what people get>

- <a small thing, also in this version>
-->

# 0.17.3 · Your copy stays yours
date: 2026-12-31

## On a PC, what you copy is there when you paste
If you copy something new while Iris is still looking for your text, or the other app stops responding, Iris leaves your copy alone.

- In short French replies on a Mac, like “Ça va ?”, Fix keeps the space you put before a question mark or an exclamation mark.

# 0.17.2 · Only the fix goes in
date: 2026-12-29

## In Obsidian, the rest of your note stays as it is
Quick Fix and Replace now change only the words Iris changed. Your headings, lists, links and empty lines stay, and so does all of a long note, on screen or not. If a rewrite can't go in safely, Iris leaves your note alone, says “copied”, and the text is ready to paste.

## Your fix takes the old text's place, in older apps too
On a PC, some older apps have text boxes where Ctrl+A does nothing. Quick Fix and Replace now swap the whole text there. If Iris can't be sure of that, it leaves your text alone, says “copied”, and the fix is ready to paste.

- If you go on writing in your text while Iris's panel is open, or click into another box, Replace no longer writes over your new words or into that box. Iris leaves your text alone, says “copied”, and the answer is ready to paste.
- The empty lines between your paragraphs stay when Iris fixes your text in Chrome, and on a PC in Edge and apps built like them too.
- In code editors like Notepad++, where Iris can only read what you select, Quick Fix now asks you to select some text first when nothing is.
- In a list where some lines are nearly the same, Fix keeps every line in its own place, with the mark you put in front of it.
- On a Mac with Best quality, an answer that ends with one of the newest emoji, or a letter of a rare script, now arrives with it.

# 0.17.1 · Right where it goes
date: 2026-12-28

## Replace finds your text, even with Spotlight open
On a Mac, open Spotlight while Iris is showing you a fix, click Replace, and the fix still goes into your text. If it can't, Iris says “copied” and the fix is ready to paste.

## Quick Fix stays out of your way
If you type on or go to another window while Quick Fix is checking, Iris pastes nothing and tells you why. And a fix that took long is no longer thrown away: where Iris can't tell if your text is still the same, it shows you the fix, and you press Replace.

## Iris tells you when a tone leaves something out
When a tone like Professional or Friendly skips a good part of a long text, you see “Part of your text is missing” before you press Replace, with the key to try again beside it.

- While it's open, Iris now looks for a new version about once an hour, so you hear about an urgent fix sooner.

# 0.17.0 · A sharper eye
date: 2026-12-28

## Fix catches more mistakes with Fast and Tiny
If you use the Fast or Tiny model, Fix now finds and corrects more of what's wrong. The first time, Iris downloads a small extra file for it by itself, at most 170 MB, and uses it from the next time the model starts. Until then, Fix works as it did.

## Report a problem without the detective work
Press “Report a bug” in Settings and Iris writes the report for you: which version you have, what kind of computer, and what Iris did just before. You see every word of it first, and nothing goes anywhere until you press “Open on GitHub”, or copy it and paste it yourself. What you write and what Iris answers are never in it, unless you add an example.

## Your graphics card stays on the job
On Windows, you can close or update Iris while it's waking up and it keeps using your graphics card. If an earlier Iris had given up on your card, this one tries it again.

- Press Tab for another tone and Iris starts writing it right away, as it does when you click one.
- When Iris keeps stopping or an update won't install, “Report this” is right beside the message.
- So you have something to report, Iris remembers what it did for 7 days, only on your computer and never with your text. Delete it any time in Settings › Privacy.

# 0.16.0 · Your keys, your way
date: 2026-12-26

## Pick the keys you press in the panel
Settings › Shortcuts lists every key that works while the panel is open. Click one, press the key you'd rather use, and the panel shows it from then on. If that key already does something else, the two can swap. On a Mac whose number row needs Shift, as on a French keyboard, the number keys alone now pick a tone.

## Press R to try again
There's nothing to hold down anymore: one key asks Iris for another go. If you're still typing when the answer comes in, it waits for you to finish. And when an answer takes a while, the panel shows the key that cancels it.

## Long messages get their ending
Iris keeps going until a long answer is finished, in Chinese, Japanese and Korean too, and a corrected list keeps every line in its place. When it can't finish, it says so and leaves your text alone. And when a tone leaves out most of a list, the panel tells you before you press Replace.

## A model download carries on where it stopped
When your connection drops, Iris waits a moment and goes on by itself, for an update too. Stop it or quit, and the next time you download that model it carries on from what you already have. Plugged in and with the lid open, your computer stays awake meanwhile, so you can start one and walk away.

## On a Mac, Iris is ready sooner
You wait less the first time you use it, when you come back after a break and when you switch models. The first check after a break goes through the first time, without asking for one more go.

- Quick Fix keeps working after you open the panel in the middle of one, and the panel still finishes after you press Quick Fix while it writes.
- Copy says “copied” once your words are there, however slow another app is to let go of the clipboard, and in T3 Code's terminal it's Copy you get, as in every other terminal.
- In Safari, Iris opens right away on words you select in a PDF or on a page you've just opened, and in any app it starts right away on a table with long gaps in it.
- With the Fast or Tiny model, a PC without a graphics card starts sooner in every tone you've used before, and a Mac checks a long text in much less memory, which it gives back when it runs short.
- Settings › Updates tells you when Iris last checked and, when Iris can't update itself, where to put the new one, and Tab and the arrow keys reach every button in the update window.
- Point at a page in Settings and its little picture plays, then rests when you leave, unless “Go easy” is on under Model & memory.
- In Settings, Change and Try look like the buttons they are, Restore shortcuts shows up once you've changed one, Words stays quick however many you keep there, and “Report a bug” stays in sight however small the window.
- “Load model now” is now “Wake Iris up”, “Remember answers” is “Keep answers ready”, and “Use anyway” beside an update is “Fix my text”.

# 0.15.2 · If at first
date: 2026-12-26

## One check after another on Windows
On a PC with a graphics card, Iris keeps going after your first fix: change the tone, try again or fix the next thing, as often as you like.

## There's always a way to the new Iris
When an update doesn't go through, you get two buttons wherever Iris tells you about it: Try again and Download. The dark one is the one most likely to work.

- If a saved update gets damaged on the way, Try again fetches a fresh one.
- If a new Iris is taken back, Settings and the menu bar stop offering it by themselves.
- With automatic checks off, Iris looks for updates only when you ask, even when an urgent one is waiting.
- The panel's shadow fades out softly over the text box below it.
- On Windows, if the graphics card keeps stopping Iris, it carries on with your PC's processor.
- On a PC with a graphics card, your first check after installing Iris is answered as quickly as the ones after it, though Iris takes longer to get ready that one time.
- When Iris needs more than a few seconds to get ready, it says that the first time can take a minute or two.

# 0.15.1 · Say it in Teams
date: 2026-12-24

## Replace works in Microsoft Teams on a Mac
Iris reads the message you're writing in the new Teams and puts the fix straight back into it, so there's nothing to copy and paste.

- When an update can't finish, Settings tells you why in plain words, right beside a Try again button, with the download just below. The next version starts with a clean page.
- After a big rewrite, the panel shows the keys for another go, right beside the note to read it first.
- If a newer Iris comes out before you've updated, Settings and the menu bar offer you the newest one.
- An app with a long name is easy to recognise in the panel: you see how its name starts, like “T3 Code…”.
- The percentage of a download or an update stands clear of its line, so every number is easy to read.
- The words beside “Check for updates automatically” and “Choose what to fix” tell you what you get with each on or off.

# 0.15.0 · Take it or leave it
date: 2026-12-24

## Choose what to fix, or take it all
Iris fixes everything, and a click on any marked word keeps yours. Rather always take the whole answer? Turn off “Choose what to fix” in Settings › General: you still see what changed, and a stray click does nothing.

## Your numbers stay yours in every tone
A tone now looks after the amounts and times you typed. When one clearly comes out wrong, like a price with a zero too many, Iris puts yours back.

- When Iris is asking about a word and you open the panel, the question steps aside, so Replace is always in plain view.

- The page about a new Iris in the menu bar always keeps its proper shape.

# 0.14.0 · A proper home
date: 2026-12-24

## Iris moves itself in
Open Iris straight from the download and it offers to move to Applications for you. One click and it opens from there, so it's always on your Mac and keeps itself up to date.

## Your numbers, just as you typed them
Undo a change with an amount, a time or a phone number in it, and yours comes back whole, right where you typed it. That holds even when Iris moved it or wrote it another way.

- If Iris still runs from the download when a new version is out, Updates offers the move first.

# 0.13.0 · Say it your way
date: 2026-12-23

## Keep your own words in every tone
Like most of what Professional did, but not all of it? Click a marked word to put yours back, in any tone, just as you can in Fix. Each tone remembers what you undid while the panel is open.

## Crossed out means it won't be pasted
Words that go are now crossed out by hand in blue pencil. Undo a change and the line moves from your word to Iris's, so you still see both and can change your mind. Press ↓, and the change you're on gets a soft blue box round it.

- Put back a number, a time or a phone number Iris rewrote, and all of it comes back just as you typed it.
- The bottom of the panel now always shows the key for undoing one change, whichever app you're in: press ↓ to go to it, then Space.
- Undo a change and the keys at the bottom stay where they were, instead of a count like “3 of 4 fixes” taking their place.
- Iris's handwritten notes at the bottom of the panel now line up with the keys and buttons beside them.
- A long line keeps its last letters while the panel opens, and stays clear of the paper's edge.
- Arabic and Thai letters on an answer's last line show whole, tails and all.
- An Arabic or Hebrew name in an English sentence stays in its place when it runs onto the next line.
- The note on a translated answer is shorter, so its last word isn't cut off on Windows.

# 0.12.2 · Back where it was
date: 2026-12-23

## Put moved words back in one go
Sometimes a fix moves your words, like “send to me $100” to “send $100 to me”. Click either marked place, or press Space on it, and your own order is back, with nothing lost or said twice.

- Fix now corrects more misspelt places and products, even places of two words, so New Yrok becomes New York.
- Names that end in s keep it: Carlos' laptop stays Carlos' laptop.
- The small note on why something was fixed gets it right more often.

# 0.12.1 · At home in your editor
date: 2026-12-23

## Fix what you write in VS Code on Windows
Select text in VS Code's editor and press Iris's keys: the fix goes in right where you're writing.

- On Windows, what you copied before pressing Iris's keys is still on your clipboard afterwards, even in apps that are slow to copy.
- On Windows, PyCharm and other JetBrains apps don't say whether you're in a file or in their terminal, so Iris gives you the fix to copy in both. In a file, press Ctrl+V and it goes in over the text you selected.

# 0.12.0 · Your call
date: 2026-12-22

## Keep your own words, one fix at a time
Not every fix is right for you. Click a marked word in the panel to undo just that one, and click it again to bring it back. Replace pastes exactly what you see.

## Do it from the keyboard
Press ↓ to go from fix to fix, and Space to undo the one you're on.

## See why it was fixed
Rest the pointer on a marked word, or reach it with ↓, and a small note tells you why it changed: “names need a capital letter”. When Iris isn't sure of the reason, it doesn't guess.

## Safe to use in a terminal
In Terminal, iTerm, Warp, Windows Terminal, or the terminal in VS Code, Zed, PyCharm and other JetBrains apps, select some text and press Iris's keys: the fix is ready to copy, and you paste it where you want it. In older Windows Command Prompt and PowerShell windows, it's copied for you right away. Iris reads only what you select there and never types at the prompt.

- Fix now keeps people's names the way you typed them, so Niel doesn't turn into Neil. Days, places and well-known products still get fixed.
- Undo a fix to an unusual spelling, and Iris offers to leave that word alone from now on.
- Two mistakes side by side are now marked one by one, so you can keep one word and still fix the typo next to it.
- Blank lines Fix takes out get a mark too, a small bent arrow. Click it to put them back.
- In Arabic and Hebrew, the words Fix replaces are now crossed out, as they are in English.
- In Chinese and Japanese, only the letters that changed are marked, not the whole sentence.
- With a long text, the whole panel now shows wherever you're typing, from the tones at the top to Replace at the bottom.
- On newer Macs, double-tap and hold shortcuts now work right after you type while your Mac is hiding your key presses, as some terminals and password boxes make it do. Pressing ⌃C twice there no longer sets them off.

# 0.11.0 · Room to move
date: 2026-12-22

## Keep the model on any drive
Short on space? Choose an external SSD or another drive during setup or in Settings › Model & memory. Iris moves the model without downloading it again. If you stop the move, your files stay where they were.

## Unplug the drive whenever you like
If the drive with your model isn't connected, Iris tells you which one to plug back in and carries on when it's there. It never downloads a second copy to your main drive on its own.

## Install Iris on any drive on Windows
Pick a drive and folder, or press Install to keep the usual one. If you uninstall Iris and install it again, the installer remembers your choice. From this version on, updates also finish on a PC that is slow to get going.

## Straight back to typing
On Mac, what you type right after Replace goes straight into your text, ⌘Z included, even while one of Iris's notes is still on screen. Replace also works while Iris is asking whether to keep a word. If you close Iris with Esc instead, you can carry on typing at once too, on Mac and Windows.

## Let Iris into every app, or only the ones you pick
Newer Macs (macOS 27.3 and later) ask which apps Iris may help in. Setup now shows both choices, and a note comes along to System Settings to say what to press. Replace and Quick Fix work in the apps you pick. If you use Iris somewhere it isn't allowed yet, it tells you and shows how to add that app. If your Mac keeps asking about the same app, Iris shows how to stop that.

- In Safari on Mac, Iris reads a page you've just opened the first time you press its keys, instead of saying there's nothing to read.
- Setup now shows permission, drive, download, and shortcut problems in one clear bar at the top of the page, with the next step right beside it.
- Double-tap and hold shortcuts now work again by themselves after setup, after sleep, and if Windows stops passing keys to Iris. If your Mac needs Input Monitoring turned on for them, setup and Settings say so. Iris still never reads what you type.
- Iris now spots most code you paste into a message and leaves it alone, even without backticks around it. It used to turn a small i in the middle of it into a big one.
- Fix keeps your numbers. If it gets a version, a time or a price wrong, yours goes back in and the rest of the fix stays.
- Replace can now keep your bold text, links and lists instead of putting everything back as plain text. How much stays depends on the app.
- If macOS, Windows or another app already uses one of your Iris shortcuts, Iris tells you which one in its menu and in Settings, so you can pick keys that work.
- On Mac, Iris follows your own keyboard. Replace and Quick Fix now work on French, Belgian, Turkish F and Dvorak ones, and shortcuts show the letters printed on your keys. If you see a different letter than before, the keys that call Iris haven't moved.

# 0.10.1 · Latest at a glance
date: 2026-12-18

## Clearer update status in Settings › Updates
Settings › Updates now shows your version and whether a newer Iris is out in big, scannable type right at the top, so you can tell where you stand at a glance.

## The waking animation stays until your rewrite starts
When Iris wakes from rest for a check on Windows or Mac, the coffee scene stays gently in view until the first words of your rewrite arrive instead of disappearing early.

# 0.10.0 · Open the sketchbook
date: 2026-12-17

## A sketchbook in Settings › About
Open the blue journal on the About page to flip through why Iris was made, tap the cut-out IRIS letters to recut them, and jump straight to the code on GitHub.

# 0.9.15 · Coffee while it wakes
date: 2026-12-16

## A calmer wait while Iris wakes up
While Iris warms up for your first check, your text stays in place and a small coffee scene loops gently at the bottom until your rewrite starts.

- While a new version installs, Settings › Updates shows the same rain and growing flower as Iris's menu.
- On Mac, the flower in the menu bar is white on pink, so it shows clearly on dark and light menu bars.
- The Back button in Iris's menu now highlights as you point at it.
- The hand-drawn word in the corner of each Settings page has a cleaner line that's easier on the eyes.
- Secondary buttons over blue banners now let the background show cleanly through their brushed edges.
- In Settings › General, each setting's explanation stays well clear of its choices, so you can tell at a glance what each one does.
- When a check can't go ahead, its note sits on one line, level with its question mark, and on smaller Windows screens it keeps its words before the key hints do.
- Long tone names that don't fit show both their start and their end, and VoiceOver now reads each setting's explanation and each tone's full instructions in Settings.

# 0.9.14 · English stays English
date: 2026-12-13

## English messages stay in English on Windows
A message with a greeting and a typo, like "hi hello listem nice", is fixed as English instead of being treated as Hindi and translated.

- On Windows, the first words of a longer answer show a little sooner, while a short fix still arrives whole.
- On Windows, Replace makes sure your text really changed and pastes once more if it didn't; if it still can't, it says the answer is copied so you can paste it yourself.

# 0.9.13 · Long drafts, short waits
date: 2026-12-12

## Best quality opens and answers reliably on Mac
The Best quality and earlier Lighter models now load cleanly on Mac and return consistent, complete fixes and tone rewrites on every check.

## Long drafts finish in a fraction of the time
Multi-paragraph emails, bullet lists, and longer drafts now fix and switch tones several times faster on both Mac and Windows, updating only what changed instead of writing the whole message over again.

## Windows writes answers much faster
Fixes and tone rewrites on Windows PCs without a dedicated graphics card now appear much sooner, on older two- and four-core PCs too.

## A native Iris for Windows on ARM
PCs with Snapdragon and other ARM chips get their own Iris download, which answers much faster than the regular one did there; install it over the Iris you have and your settings and model stay.

## Tones stay ready when you move between them
Glancing back at a finished tone no longer cancels the one still working, stepping quickly across tabs waits until you land, and the next tones get a head start while you read.

- Long fixes keep your place on screen instead of jumping to the bottom while updates arrive.
- While a fix or a tone is still arriving, the names, links, code and spacing in it already read exactly as they will land.
- Older and lighter Windows PCs stay responsive on long drafts, finish the entire message cleanly, and return extra memory once idle.
- Windows PCs with 4 GB of memory read long drafts faster and remember your usual tones between messages when there's room.
- Opening an older copy of Iris keeps your glossary, tones and shortcuts; only a choice it doesn't know yet goes back to its default.
- On Windows, you can set a shortcut by tapping the same Ctrl or Alt key twice in Settings.
- Left-click or right-click the white flower by the Windows clock to open the same light menu.
- In Notepad on Windows, the shortcut reads your text and Replace lands in it every time, even when letting go of the keys selects Notepad's File menu.

# 0.9.12 · Light on its feet
date: 2026-12-10

## Faster answers on Mac and Windows
Iris now opens, reads your text, and delivers fixes and tone switches noticeably faster on both Mac and Windows, including in browsers, chat apps, and longer drafts.

## Smoother panel, Settings, and menu bar
Opening the panel, switching tones, scrolling long drafts with smart quotes or other languages, and browsing Settings now stay smooth while using far less memory and battery in the background.

- Quick Fix finishes right away on clean or short messages without flashing an extra checking message.
- Pressing Return or Tab works as soon as a ready answer begins opening.
- First-time checks after launch and switching between tones stay quick on both Mac and Windows.
- Opening the app list in Settings and visiting About now open right away without pausing.

# 0.9.11 · All at once
date: 2026-12-09

## Much faster answers on every Windows PC
Iris now runs over twice as fast on Windows—even on older, CPU-only, and 8 GB laptops—by keeping Fix and your favorite tones ready in memory, matching threads cleanly to performance cores, using integrated graphics on 8 GB laptops for lighter models, and reading your text without waiting on slow apps.

## Answers arrive in one beat, not a trickle
On Windows, Iris now lets quick checks finish behind the bud and bloom straight into your finished changes, just like on Mac. When a longer draft takes an extra moment on a slower PC, words land in clean phrases rather than one piece at a time.

- Older and two-core Windows PCs now default to the lighter Tiny model so answers stay snappy out of the box.

# 0.9.10 · Instant switch
date: 2026-12-09

## Faster startup and tone switching on Windows graphics cards
On Windows PCs with a Vulkan graphics card, Iris now keeps its compiled GPU shaders in its own disk cache so cold starts stay quick across reboots, and keeps Fix alongside your recent tones hot in GPU memory so switching tones feels immediate.

# 0.9.9 · Fresh print
date: 2026-12-09

## A new Iris app icon for Mac and Windows
Iris now wears a layered sky-and-paper app icon across Mac, Windows, and first-time setup, so the flower stands out cleanly on light and dark desktops alike.

## Windows now uses your graphics card automatically
When your Windows PC has a Vulkan-capable graphics card, Iris now runs its writing model on the GPU automatically for much faster fixes and tone rewrites, while keeping safe memory headroom for the rest of your PC and falling back quietly to the CPU whenever needed.

- Best quality now fits its transformer layers cleanly on 4–6 GB graphics cards, and repeated checks reuse the prompt in place for quicker back-to-back answers.

# 0.9.8 · True to the app
date: 2026-12-07

## First-time setup now shows the real Iris
Every preview during first-time setup now matches what you actually see in Iris: the Welcome example looks like the real panel, Accessibility shows Iris's white app icon and live switch, the model picker shows English, Hindi, and Mac memory guidance, and the Settings tour while downloading shows real tones, words, apps, and keycaps.

- Double-tap and hold shortcuts now show which side of the keyboard to press across the menu bar, Settings, and setup instead of repeating the same key symbol.
- The setup practice step now shows real keycaps for Tab, Return, and Quick Fix.

# 0.9.7 · Clear at a glance
date: 2026-12-07

## Updates show real progress everywhere
Clicking Update & reopen in Settings now shows Iris's resting flower and a live progress bar alongside the menu bar, recovers cleanly if an install stops, and lets you install a ready update right away so you always know how far along it is.

## The menu bar and Settings now agree
When another app claims your shortcut, a chosen model hasn't been downloaded yet, or an update fails, both the menu bar and Settings now tell you the same clear story with a direct action right where you are, and hovering the menu bar flower shows Iris's live status.

## Smarter Quick Fix and cleaner shortcuts
Quick Fix now opens the panel with a clear retry message so you keep your tone when a check needs another try, the shortcut practice box respects standard copy, undo, and window keys, and granting Accessibility during first-time setup activates your shortcuts right away.

## Much quicker fixes on Best quality
On Best quality, Fix now checks what you wrote and only rewrites the sentences that actually have mistakes, so clean messages and quick tweaks come back much faster while keeping the rest of your wording untouched.

- Switching to the updated Best quality model on Windows clears out the older model file automatically.
- Clicking Download, Delete, or Use on a model card runs only that button, and switching models stays locked while a download is running.
- Narrow Settings windows scale the reminder preview cleanly inside its frame, and menu lists keep their scrollbar in step when scrolling with the wheel.
- Adding a word or tone name that is already on your list explains why right away, and Apps shows when no apps are turned off or when an app uses a hidden tone.
- Keeping the menu bar icon hidden explains when an urgent update brings the flower back temporarily, and menu bar reminders stay inside the screen near edges.

# 0.9.6 · Updates in one click
date: 2026-12-07

## Update right from the notice
When a new Iris is ready, a quiet notice appears with Update & reopen and Later buttons right on it, stays put while you click elsewhere, and shows download progress without vanishing.

## Quiet reminders where you already look
A single-line update row at the bottom of the panel and a small pink dot beside Updates in Settings let you see when a newer Iris is waiting without getting in the way of your writing.

- Recommended updates download quietly ahead of time so installing takes a moment, and clicking Later holds off only on that version instead of muting future releases.
- When an urgent fix is needed, Quick Fix shows a clickable notice with Update & reopen instead of disappearing on your next keystroke, and pressing Quick Fix again brings up the full update window.
- Clicking Update & reopen in the menu bar keeps download progress in view, and any failed download surfaces a Try again and Download prompt instead of failing quietly.
- Opening Iris from the Start menu on Windows now lands straight on Updates when a new version is waiting.

# 0.9.5 · Smooth start
date: 2026-12-07

## A smoother flower and faster opening when waking up
The iris now moves smoothly while waiting for an answer instead of stepping in fits and starts, opens the panel right away when a model is waking up, and starts showing words as soon as the first ones arrive.

## Quicker first answers on Best quality
Best quality now wakes up ready to write at full speed on your very first check instead of catching up on the second one, and prepares the other tones right after so switching tabs feels immediate.

## Important updates arrive on launch and wake
Iris now checks for new releases when it opens or your computer wakes from sleep, remembers a pending update across restarts, and still lets you know when your Mac's menu bar hides automatically.

## Faster, lighter writing on Windows
On Windows, Iris now runs its writing model directly inside the app, cutting memory use nearly in half, finishing long drafts much faster, shrinking the installer, and recovering automatically if anything interrupts a check.

- Settings pages now show the right scrollbar as soon as you switch tabs.
- Fast and Tiny open and answer on Mac again.
- Interrupted model downloads no longer appear finished in Settings, and switching to a model that is already on disk clears earlier download trouble from the menu bar right away.
- The star in setup headlines, scrolling banners, the Settings margin, and update letters now matches everywhere across Iris.
- Drafts with accented letters, emoji, or non-Latin text keep accurate highlights and protected links, and switching models or cancelling a check frees memory promptly.
- Urgent update notices stay active even when automatic update checks are turned off, interrupted update downloads retry cleanly, and long drafts keep full room and reliable Undo across Mac and Windows.

# 0.9.4 · Faster fixes
date: 2026-12-03

## Much quicker fixes on Fast and Tiny
On Fast and Tiny, Fix now checks what you wrote and only rewrites the sentences that actually have mistakes, so clean messages and quick tweaks come back much faster while keeping the rest of your wording untouched.

## Lighter downloads and memory on Windows
Fast and Tiny now take less room on disk (1.2 GB and 471 MB on Windows) and use less memory on 4 GB and 8 GB computers, and switching to the updated models clears out the older model files automatically.

- Checking English drafts on Windows starts faster without waiting on system dictionaries when it doesn't need them.

# 0.9.3 · Quiet notes
date: 2026-12-02

## Updates that just say they're ready
When a new Iris is out, the menu bar, the update window, and the note by your text simply say a new Iris is ready, with no version numbers to puzzle over.

- Settings › About now shows which Iris you have, quietly under the maker's name.

# 0.9.2 · Fits the page
date: 2026-12-02

## Every script reads cleanly in the panel
Chinese, Japanese, Arabic, accented names, and emoji now wrap inside the paper, keep their pink highlights right under the changed words, and show clearly on tabs and app labels.

## Room for every tone, warning, and screen
The panel now narrows cleanly on smaller and zoomed-in screens so Replace always stays within reach, keeps long custom tone bars inside the paper with full names on hover, and shows the full rewrite warning alongside long app names.

## The menu bar stays neat on every screen
Long menu commands, custom shortcuts, update notices, and multi-language release notes now stay inside the menu bar card, and opening Iris near a screen edge keeps the card on screen with its pointer still aimed at the flower.

## Buttons and menus that are easy to tell apart
A second button now matches the main one beside it, only lighter, and menus you pick from match the text boxes next to them and open as a numbered paper list, so you can tell at a glance what each control does.

## Keys that look the same wherever you meet them
Every key Iris shows you, from the hints under the panel and the keys on its buttons to your shortcuts in Settings and the keys in setup, now looks like the same real key, so the keys you're asked to press are easy to spot and always look alike.

- Translated drafts keep the original text to three lines, with the full original available on hover.
- When you only keep one tone, the panel hides the Next Tone shortcut, and blank tone or app names stay out of the way.
- Long drafts open swiftly in the panel, and longer notices wrap cleanly onto two lines so shortcuts stay on the sheet.
- Custom tone names are kept short and distinct when you add them in Settings › Tones.
- Setup ends on one simple page: Iris sways in the breeze and lets its petals go, butterflies circle its flower in your Mac's menu bar, and your keys, Open at login, and Done sit together, without sending you off to Settings.
- Throughout setup, Iris's flower grows up out of a patch of earth in the meadow, like on the website.
- On smaller or zoomed-in displays, taller menu bar and update cards scroll cleanly instead of pushing Quit or Update off the bottom, and zoomed-in logos and key labels stay sharp.

# 0.9.0 · First look
date: 2026-12-02

## A first-time setup that comes alive before asking for anything
First-time setup now opens with Iris's flower and a live Fix, Friendly, and Shorter preview, then walks you through allowing Iris, picking a model while seeing how each one fixes the same sentence, and trying your shortcut beside Iris's watching bud.

## Make Iris yours while the model downloads
While your model downloads under the raining garden, you can cross out apps where Iris should stay quiet, add words you never want changed, and preview opening the panel above or below your text, all saved straight to Settings.

- The setup window resizes cleanly from compact laptop screens up to wide monitors, keeping its primary action in view at every size.

# 0.8.0 · Press it, see it
date: 2026-12-01

## Try your shortcuts right where you set them
Settings › Shortcuts now gives you a live practice box where you can press your shortcuts and watch Iris open or fix your sentence on the spot, then click either shortcut below it to record a new one.

## Tap a key twice or hold it to call Iris
Shortcuts no longer have to be multi-key chords: you can now double-tap or hold a single modifier key such as left Control or right Option, with separate left and right keys and clear warnings if a shortcut clashes with your system.

## Tap Control twice for Quick Fix
New installs now use tapping left Control twice for Quick Fix on both Mac and Windows, so you can fix a sentence with one hand. Anyone who already set up Iris keeps their existing shortcut unchanged.

## Iris's menu by the clock on Windows
Clicking the Iris flower by the clock on Windows now opens the full Iris menu — live garden, Check text, Quick Fix, model controls, Settings, and update checks — right above the taskbar, while right-clicking keeps a quick Open Iris and Quit Iris menu.

## Quiet update notices and safer installs
Iris now checks quietly for new releases on GitHub and lets you install them when you have a minute, with real download progress and a Cancel button. If a version has a serious bug, Iris asks you to update before checking text and walks you straight to the fix; you can turn automatic checks off anytime in Settings › Updates.

- Once setup is complete, Setup no longer takes up a row in Iris's menu; you can still open it anytime from Settings › General.
- On Mac, a new Hide menu bar icon switch in Settings › General keeps Iris out of your menu bar — open Iris from Spotlight or Applications whenever you want Settings back.
- Widening or maximizing Settings keeps the page and its footer centered on the sheet on both Mac and Windows.
- First-time setup's practice box is taller so the full practice sentence fits comfortably with no scrollbar strip.
- Dropdown menus in Settings now open in Iris's own textured pink menus with app icons and full keyboard navigation on both Mac and Windows, and buttons, pickers, and checkboxes share the same pink look as the switches.
- The status words across the blue banner in Settings › Model & memory and Iris's menu now scroll gently from left to right whenever the window is open, and stay still when Reduce Motion or light mode is on.

# 0.7.0 · Light on its feet
date: 2026-11-30

## Fast and Tiny models for 4 GB and 8 GB computers
Iris now offers two smaller models alongside Best quality: Fast (1.1 GB on Mac, 1.2 GB on Windows) and Tiny (444 MB on Mac, 505 MB on Windows). Fast matches the earlier lighter model in English at half the download and memory, and Tiny brings Iris comfortably to 4 GB Windows laptops. Anyone who already downloaded the earlier lighter model keeps it until they choose to switch.

## Ctrl+Alt+G opens Iris on Windows
On Windows, Iris now opens with Ctrl+Alt+G and runs Quick Fix with Ctrl+Alt+Shift+G, matching the Mac keys and avoiding conflicts with the Windows key. Anyone who kept the earlier default switches over automatically, while custom shortcuts stay as you set them.

- If another app already holds your Windows shortcut, Iris always notices and lets you know right away.

# 0.6.1 · Fits any screen
date: 2026-11-29

## Settings and setup fit any screen
Settings and first-time setup open sized to fit your screen, can be resized to any width or height, and show a small ink scrollbar whenever a page has more below, so you can always reach the bottom on smaller laptops or zoomed displays.

## The setup garden grows live while you download
During first-time setup and model downloads in Settings › Model & memory, the cloud rains, the flower sways, and the butterflies fly live, even on older computers with light mode turned on.

- On Windows, Settings and setup include ink minimize, maximize, and close buttons in the corner and support dragging, resizing, and double-clicking the top edge.

# 0.6.0 · Room to breathe
date: 2026-11-25

## Smoother on slower computers
Iris uses far less memory and processor time while writing an answer, and finishes long drafts on slower computers without cutting off partway through. A new switch in Settings › Model & memory (on by default with 8 GB or less) keeps motion quieter and leaves more room for your other apps.

## The panel grows with your answer
While an answer comes in word by word, the panel grows a line at a time to fit it, so the words never run over its buttons, even on a slower computer. A very long answer fills up to about half your screen and scrolls for the rest, with the tones always in view.

- A long answer shows a small ink scrollbar beside it and fades softly into the paper where there's more to read, so you always know to scroll; drag the scrollbar, or use the up and down arrow keys.
- Pointing at "Use this one" in Settings › Model & memory previews the pink ring around that model before you switch, and the page's corner lettering is easier to read.

# 0.5.0 · Right there
date: 2026-11-24

## Iris on Windows
Iris now comes to Windows PCs as a beta: press Ctrl+Win+G in any app and the same panel, tones and Replace are there, with the flower by the clock and everything still on your own computer.

## Answers arrive faster
Fixes and tone rewrites start showing sooner and finish up to twice as fast, especially on longer messages, while using less memory, however long Iris stays open and whenever you switch models.

## The panel opens as soon as the answer is ready
When you press the shortcut, the panel opens the moment Iris has its answer, most times about a second sooner. The flower's full arrival plays your first few times, the first time each day and now and then after that, so it stays a treat instead of a wait.

## Messages stay on your screen
A message beside a box near the edge of your screen, or by your pointer there, now always fits on the screen, so you can read all of it.

## Download a model right where you pick it
Choosing a model in Settings › Model & memory that isn't on your computer yet tells you straight away and puts a Download button right under it, so you never find out only when you press your shortcut.

- Pressing your shortcut reads your box and starts checking right away, and switching between tones stays quick even after you've tried them all.
- Switching back to a tone you already checked is instant, and Settings › General › Remember answers lets you pick Off, While open, or Recent; switching tones paints the pink brushstroke smoothly onto the next tab while the panel eases to the new height.
- When Iris can't fix something, it says why at the bottom left of the panel, where "looks good" appears, so you always know where to look.
- Typing in a window that floats above the others, like a launcher's, Iris and its messages open in front of it, never behind.
- If you built Iris yourself, Check for Updates installs the latest Iris even while you're working on something else in its project folder, and leaves your work as it is.
- Apps you turned Iris off in are never read when you press a shortcut, and your clipboard comes back as you left it even in slower apps or back-to-back replacements.
- The panel shows the tones you turned on or added in Settings, opens on each app's chosen starting tone, and lets you jump to any of them with keys 1–6.
- Pressing your shortcut right after closing the panel opens it again straight away, and closing Settings while choosing a new shortcut leaves your shortcuts working.

# 0.4.0 · Delivered to your door
date: 2026-11-20

## Updates install themselves
When a new Iris is out, Update & reopen downloads it, makes sure it really is Iris, puts it in place and opens it. Your settings and your model stay, and there's nothing to download or drag by hand.

- The words up the side of Settings sit right on the page, with the star between them a size bigger, the same star as in setup.

# 0.3.0 · Taught to write
date: 2026-11-18

## Two models trained for Iris
Best quality and Lighter learned Iris's jobs from thousands of worked examples. Fix corrects your mistakes and leaves the rest of your message alone, the tones keep everything you said, Funny lands a joke where one fits, and Hindi and Hinglish come out better. Both take less memory than the models they replace and answer sooner.

## See which model suits your Mac
Setup and Settings › Model & memory show what each model is good at, in English, in Hindi and in speed, and the memory it takes, and say which one suits your Mac.

- If you used Iris before, your model stays until you pick a new one. It waits under Earlier models on this Mac, where you can delete it to free the disk.
- Setup is a little taller, so the models and the Download button fit on the page together.
- Funny's description on the Tones page says what it does now: one light touch of humour beside your message, and only a tidy message where a joke doesn't fit.

# 0.2.3 · Nothing left out
date: 2026-11-17

## A tone keeps everything you said
Professional used to make a message polite by leaving parts of it out. Now your complaint, your apology, your thanks, your "I know you're busy" and your "maybe" all stay, put in calm, professional words of its own. Friendly, Shorter and Clearer keep more of what you wrote too.

- Settings is a shorter window that leaves room on your screen. A long page scrolls inside it.
- The big lettering at the top of each Settings page sits in the same spot on every page, the drawn word right across the middle of the pale one behind it.
- When you check for updates, you see Iris go off to ask, and the answer arrives as a note with what it found.
- Updates prints what's new in your version right on the page. Click another version's cover to read its changes.
- About opens on the iris in a sunny meadow, quietly alive: the grass stirs in a soft breeze, light falls through the air, butterflies drift by. A button in its corner pauses it, and the catches with it. Under it, why Iris exists: its highlighted catches change on their own, each set a size up, with a little blue character who isn't happy about it, and a click shows the next one. Then what's behind Iris with a link for each, the way Privacy does.
- The panel names your app on its own beside the button, without "into" or "nothing to change in" before it.
- The words Iris puts in sit on their pink again, so you can see at a glance what it changed next to what it crossed out.
- VoiceOver reads the button under your pointer in Settings, not the paper behind it.
- Quick Fix in the menu bar menu has a magic wand beside it, in place of a raised hand that looked like a stop sign.

# 0.2.2 · A tidier desk
date: 2026-11-10

## Updates and About, each on one page
Updates shows the version you have with the button to check right beside it, over the shelf of versions. About has who made Iris, the facts about your copy, and every link in one place. Neither needs scrolling.

- The small line of words up the side of Settings sits lower, away from the list of pages.
- Quick Fix leaves the model asleep where Iris is off.
- Your clipboard comes back, even from a slow app.
- The menu bar menu always opens on its commands.
- After Set up later, nothing downloads until you're back.
- A model changed mid-check offers Try again.

# 0.2.1 · A careful hand
date: 2026-11-10

## Quick Fix asks before a big cut
When a fix would drop a good part of what you wrote, Iris shows it to you first instead of replacing your text.

## Your commas and spacing stay yours
Iris changes only what it fixed. Numbers like 1,000, links, lists and the spacing in the rest of your text come back exactly as you typed them.

## Fix takes your sentence as it is
A sentence like "the user wants dark mode" or "please provide the invoice" is corrected like any other.

## Your clipboard stays yours
What you copied is still there after you press the keys twice or in an empty box. If the app you were writing in has gone, Iris keeps the fix on your clipboard for you to paste, and never pastes it somewhere else.

## The pen follows your keyboard
Move through Iris with Tab and a pen ring shows which switch, checkbox, choice or picker you're on, the same ring the buttons have.

- Quick Fix replaces your text in apps where Iris reads it by copying what you selected.
- If you chose the small message for text with nothing to fix, you get it every time, also for text Iris has checked before.
- A message that starts with "Output:" or "Corrected:" keeps those words, and a list numbered i. keeps its small i.
- Iris catches a misspelled first word on a new line.
- VoiceOver says what Iris is doing when you open its menu, names each choice in Settings, and says which model suits this Mac during setup.
- If an update stops part way or the connection stalls, Iris tells you in plain words and you can try again.
- Your shortcuts work again as soon as you click away from choosing new keys.

# 0.2.0 · Turn the pages
date: 2026-11-09

## Every version, a book to open
See what changed in each version of Iris by opening it like a little book: turn the pages, one change to a panel, and close it when you're done.

## Browse every version with a swipe
Swipe sideways over the shelf, or click older and newer under it, to glide through every version of Iris. Let go and the nearest one comes forward with what's in it.

## Buttons you can feel
The main button on every screen answers your pointer and your click, and shows clearly where you are when you move with the keyboard.

- VoiceOver reads only the pages of a book that are open in front of you.
- Arrows on buttons and links show which way each one takes you, and links that open your browser are marked ↗.
- Every Settings page fits the window, however little is on it.
- Update & reopen installs the newest Iris every time, and opens on it.
- Fix leaves a phrase that was already right, like "bold with your ideas", the way you wrote it.
- Iris reads what you're writing on a web page in Brave and browsers like it, such as a post on X, without you selecting it first. The first time after the browser opens can take a few seconds.

# 0.1.0 · First print
date: 2026-11-07

## Fix and four tones
Fix corrects grammar and spelling and keeps your words. Professional, Friendly, Shorter and Clearer are one key away.

## Quick Fix
Fixes the text box you're in and replaces it straight away. Big rewrites open the panel so you can look first.

## Words Iris never changes
Names, product terms and jargon stay exactly as you wrote them. Put a word back and Iris learns it.

## Your style, your apps
Your own tones and style, a starting tone for each app, and Iris turned off where it shouldn't read.

## Runs on this Mac
The model runs here with Apple's MLX, and works offline once it's downloaded.

- Writing in Hinglish or another language? Fix turns it into English and shows your original beside it.
- The flower in the menu bar shows what Iris is doing.
- Iris frees the model's memory when you haven't used it for a while.
- Setup in three steps: allow, get the model, try it.
