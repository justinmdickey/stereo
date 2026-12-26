# Stereo design

## Design tokens

Approved from the mockups. Dark (OLED black) is the default; a Light theme exists since 2026-12 and is picked in Settings > Appearance > Theme (System / Light / Dark). Values below are the dark column; the light column follows.

| Token       | Value     | Use                        |
|-------------|-----------|----------------------------|
| background  | `#000000` | Screen background (OLED)   |
| surface     | `#0E0E0E` | Cards, sheets              |
| raised      | `#141414` | Elevated elements          |
| hairline    | `#1A1A1A` | 1px separators             |
| track       | `#262626` | Progress track, inputs     |
| text        | `#F2F2F2` | Primary text               |
| secondary   | `#A6A6A6` | Secondary text             |
| muted       | `#8C8C8C` | Hints, disabled            |
| accent      | `#E9B949` (Gold, the default) | Interactive highlight, swappable (below) |
| data mid    | accent at 47% over black (`#6E5822` in Gold) | Chart marks only, never text |
| data high   | accent at 72% over black (`#A98634` in Gold) | Chart marks only, never text |
| accent dim  | accent at 25% over black (`#3A2F14` in Gold) | Quiet fills (clock step, DJ break) |

- **Theme (both apps):** Settings > Appearance (Preferences > Appearance on Linux) has **Theme** above Accent, a choice row:
  System, Light, Dark. Applied live and saved (Android: `ui` preferences, `theme`; Linux: `config.json`, `theme`, both the
  label). Default Dark; an unknown saved value means Dark. System follows the phone or the desktop. Android keeps the tokens in
  `Color.kt` (`Palette.DARK` / `Palette.LIGHT`, read live through `ThemeState`); Linux in `linux/src/theme.rs`, with
  `assets/style.css` placeholders and libadwaita's colour scheme (force dark / force light / follow).

  | Token     | Dark      | Light     |
  |-----------|-----------|-----------|
  | background| `#000000` | `#F1F1EE` |
  | surface   | `#0E0E0E` | `#F9F9F7` |
  | raised    | `#141414` | `#FFFFFF` |
  | hairline  | `#1A1A1A` | `#E4E4E0` |
  | track     | `#262626` | `#D6D6D1` |
  | text      | `#F2F2F2` | `#161616` |
  | secondary | `#A6A6A6` | `#575757` |
  | muted     | `#8C8C8C` | `#696969` |
  | error     | `#CF6679` | `#B3261E` |
  | success   | `#22C55E` | `#157A3C` |
  | warning   | `#F59E0B` | `#A3530A` |
  | info      | `#3B82F6` | `#1F5FCC` |

  Scrim is black at 60% (40% in light; 60% over pictures in both). Accent fills and the black on-accent ink are the same in both
  themes. Accent used as **foreground** (text, icons, thin lines) goes through `accentText`: the swatch in dark; in light Orange
  `#AC5002`, Red `#C53046`, Pink `#B0417D`, Purple `#7950D2`, Blue `#1A68CC`, Teal `#03776D`, Green `#017C1C`, and **Gold stays
  bright `#E9B949`** by decision. Derived tones (dim, data mid, data high, the 13%/20% wash) mix over the current ground, not
  over black. Text drawn on artwork and on the generated dark mix covers stays light (`OnArt`). No literal black or white
  anywhere outside the theme files; Android has a guard test with an allow-list.
  **Stays dark in every theme:** the Wrapped share image and the Linux Wrapped cards, the Android system splash and XML window
  background (before Compose draws), the launcher icon, widget picker previews, the mix cover art. Not live on Linux until a page
  is rebuilt: the mobile header's back-arrow icon. Dev note: the emulator reaches a mock server via `adb reverse`, then use
  `http://127.0.0.1:PORT`.
- **Accent swap (both apps):** Settings > Appearance (Preferences > Appearance on Linux) has **Accent**, a row of eight round
  swatches, the picked one ringed with a check. Gold `#E9B949` (default), Orange `#F08A4B`, Red `#E5646E`, Pink `#E883B5`,
  Purple `#A98BFF`, Blue `#5B9BF5`, Teal `#3CC4B5`, Green `#6CC56F` (the same set as the Widgets app; each has at least 4.5:1
  on black). It applies at once everywhere the accent shows, including the wordmark's e's and arch, the Wrapped share image
  and the Android widgets, and is saved (Android: `ui` preferences, `accent`; Linux: `config.json`, `accent`, both the
  swatch name). Text and icons on an accent fill are black or white, whichever contrasts (`on accent`). No custom hex. The
  palette lives in one file per app (`AccentColor.kt`, `linux/src/accent.rs`); a test fails on a gold literal anywhere else.
  The launcher icon, the genre colours and the mix cover gradients are not the accent and do not change.
- **Font:** Inter, fallback system sans.
- **Radii:** covers `8dp`, mini player `10dp`, pills `17dp`.

## Layout

**Android:** bottom navigation with five tabs, in this order: **Home**,
**Library**, **Search** (centre), **Playlists**, **Radio** (far right). A
**mini player** sits above the tab bar; tapping it opens the full-screen
**Now Playing**.

**Linux desktop:** nav sidebar with the same destinations in the same order
(Home, Library, Search, Playlists, Radio; Search is a nav entry that opens a Search page, there is no header search field),
a bottom player bar, and a now-playing panel on the right. How these adapt to
the window width, and what the bar and the panel are each for, is specified in
**Desktop responsive layout** below.

## One app, two builds

Android and Linux are the same product and must not drift. Any change to a
shared element (navigation order, the tokens above, seek/volume bar style,
caption sizes, square art, album/playlist header layout, wording) is made in
**both** apps in the same round, and this file is updated when a shared
decision changes. Platform-only details (desktop sidebars and window
resizing, Android gestures) are the only accepted differences.

- **Seek bar:** 10dp rounded bar, accent played / track rest, upright 4x24
  pill thumb with a 4dp gap each side (Android `SeekBar.kt`, Linux
  `ui/slider.rs`). The desktop volume slider uses exactly the same geometry (10 px bar, 4x24 thumb), not a
  thinner one, and sits on the same row as the seek bar. Android has no in-app volume slider; if it gets one, it
  uses this geometry too.
- **Wordmark:** the app name is the Stereo wordmark (white letters, gold e's and arch), never plain text, wherever it
  is a title: Android Home top bar and sign-in (`res/drawable/wordmark.xml`, ~27dp high), Linux header
  (`assets/wordmark.svg`). Same artwork and colours.
- **Resume across devices (savePlayQueue / getPlayQueue):** both apps save the queue (ids, current, position) on
  track change, pause/stop, seek, about every 30 s while playing, and on background/focus loss or close. Saves are
  debounced (2 s), fire-and-forget, silent on failure and retried; nothing is written until this device has played
  or changed something itself, so a restored queue never overwrites another device's newer one. Form POST, at most
  500 ids centred on the current song. Client names (`c`): **"Stereo Android"**, **"Stereo Desktop"**. On start, and
  on regaining focus after 5+ minutes, the app calls getPlayQueue. Rule: offer it iff the server's `changedBy` is
  not this app (the server history is linear, so no clock comparison) and it was not already answered and it is not
  where this device already is (same song, within 5 s). The offer is a non-modal banner (Android) or toast
  (Linux), "Continue from <client>: <Song> · m:ss" with **Resume**; Resume loads the queue paused, never autoplays,
  and nothing replaces a playing queue without that tap. With no local queue at launch it loads paused directly.
  Radio queues are never saved.
- **Streaming quality:** Original (raw file), High (Opus 192), Normal (Opus 128), Low (Opus 64). Android has two
  settings, **On Wi-Fi** (default Original) and **On mobile data** (default Normal; metered counts as mobile);
  Linux has one (default Original) in Preferences > Playback. A lossless source is transcoded at any tier below
  Original; a lossy source only when its bitrate is above the target, otherwise it streams raw (`format=raw`).
  Original sends `format=raw` explicitly. The now-playing format line is honest about what is actually streamed:
  "Opus · 128 kbps (from FLAC)". Navidrome's transcoded streams have no length and ignore Range, so seeking in
  one reloads the stream with `timeOffset` (whole seconds) and shows the song's own duration; Android does this in
  `TranscodeSeekPlayer`, Linux in `player.rs` (300 ms debounce). Gapless is unchanged: the next track is queued
  with the same rules. A change of setting applies to the next track opened. **Downloads are always the original
  file** (Android offline downloads use `format=raw`).
- **Buffer ahead:** while a song plays, the next songs of the queue (in play order, so shuffle and repeat are honoured)
  are fetched into a bounded cache, one at a time, so playback goes on through a connection drop. Setting **Buffer
  ahead** in Playback: Off, 3, 5 (default), 10 songs; **Buffer on mobile data** (default off, greyed while Off): without
  it only an unmetered network is used. A song is stored as what is actually played (the raw file, or Opus at the
  chosen rate), so a quality change never serves the wrong bytes; a transcoded stream is kept only if the whole of it
  arrived (the server ignores Range there), and a transcoded tail after a seek is never kept. A song already stored
  is not fetched again, the list is recomputed when the queue, shuffle, repeat, quality, setting or network changes
  (a fetch whose song is no longer wanted is dropped), and a fetch needs playback to be running. The cache is capped at
  512 MB, least recently used out first, and never touches the songs that are playing or wanted. Android: Media3
  `SimpleCache` in the app cache directory, the player reads through it (`QueueBufferCache`, `QueuePrefetcher`), explicit
  downloads are separate files and never enter it. Linux: files in `~/.cache/stereo/buffer` (`buffer.rs`), played as local
  files when whole (they seek like any file); Linux has no downloads.
- **Song lists with thumbnails:** every song list that is not an album page (playlists, search results, mixes, genre
  lists, favorites, the Up next queue) shows a square cover thumbnail on the left (48dp on Android, 48px on Linux,
  radius 6, requested from `getCoverArt` at 128 px on Android and 96 px on Linux), then the title with the artist
  under it. On wide desktop windows (700 px of list or more) the album is its own column to the right of that;
  below that it is dropped. Album pages keep track numbers and show no thumbnails.
- **Shuffle is sticky.** Play and clicking a row never turn it off. The page **Shuffle** button turns it on and starts
  on a random song. Enqueueing onto an empty queue keeps the choice. **Radio** ignores shuffle (the flag is kept but
  not applied) and refuses queueing ("Can't queue onto the radio").
- **Sync only on change.** Backgrounding or losing focus does not force a server save. The signature is a hash of the
  queue ids + the current song + the position in 5 s steps (`syncSignature` on Android, `sync::signature` on Linux);
  an unchanged signature is not pushed again, also not on close.
- **Heart:** the favorite heart is the same drawn icon on both (outline `#A6A6A6`, filled accent) in lists, album
  pages and the player. Linux embeds it as SVG and does not depend on the icon theme.
- **Format line:** "FLAC · 44.1 kHz · 1,012 kbps" (kHz and kbps when the server reports them).
- **Wording:** toasts "Added to queue" / "Added N songs to queue" (and "Playing next" / "N songs play next");
  errors with "Try again"; search hint "Search artists, albums, songs"; menu item "Add to playlist…"; Linux's
  Quality description does not mention downloads. A playback error says "Couldn't play <song>" and the player skips
  to the next song, at most 2 in a row.
- **Queue on both** (called "Up next" before Android 0.30) (Android 0.10.0, Linux 0.9.0). Same behaviour and words: header "N songs · X min"
  (singular "1 song"; under an hour "m min", at least 1; otherwise "h h m min"); Clear drops only the upcoming
  songs, the current one keeps playing, and an Undo toast/snackbar says "Cleared N songs" (puts them back on the
  end, in order); removing one song says "Removed <title>" with Undo (puts it back at its place); dragging a handle
  reorders, in shuffle mode too (the list is in play order); tapping a row jumps to it; empty text "Play an album or
  add songs from their menu."; the radio queue is read-only on Android (desktop Radio is unchanged). Android: the
  Queue sub-view of Now Playing (`ui/queue/QueueList.kt`, reached from the Queue label in the bottom row), a caption line
  "N songs · X min" with Clear at its right, then the current song under "Now playing" and "Next in queue", drag handle on
  the right, swipe either way to remove. It edits Media3's own queue through the
  MediaController (`PlaybackController.moveUpcoming/removeUpcoming/clearUpcoming`; a shuffled drag sends the new
  play order to the service as `SET_ORDER`). Edits go through the same "Sync only on change" signature, so a reorder
  or removal is pushed once and an idle app pushes nothing. Differences kept: the desktop list also shows songs
  already played above the current one and counts them; the Android list starts at the current song.
- **Sleep timer** (both, in the Now Playing menu: the "…" menu on Android's header and the desktop's Now Playing
  menu): "Sleep timer" with 15 minutes, 30 minutes, 45 minutes, 60 minutes, End of song, and "Turn off timer" while
  one runs. Toasts "Sleep timer set: 30 minutes" / "Sleep timer set: end of song", "Sleep timer off", and when it
  fires playback pauses and says "Sleep timer: paused". End of song pauses as the song ends instead of starting the
  next. Android also shows the time left under the controls and holds Go to album / Go to artist in the same menu.
- **Unsent plays are kept** (both): a finished play is written to disk first, then sent with `scrobble(id,
  submission=true, time=<original play time, ms since epoch>)`, so a play made offline lands at the time it
  happened (the owner's monthly listening stats depend on it). A failed send (offline, network, 5xx, 408/429) stays
  queued and is retried at app start, after the next play and every 5 minutes; only another 4xx drops it. Capped at
  500 (oldest go), duplicates of (song, time) ignored, survives restarts. Android also keys each play to its account.
- **Resume offer** on Linux stays until it is answered (no timeout), like the Android banner.
- **Now-playing scrobble:** at track start both apps send `scrobble(id, submission=false)`; the real scrobble follows
  at the usual point.
- **Play button colours:** the page **Play** button is accent; the big play button in Now Playing (Android, and the Linux
  panel in its *player* form under 720 px) is a white circle with a black glyph; the mini player and bar play buttons are a plain glyph. Pause/resume use the
  same colours.
- **Tab reselect:** tapping the tab you are already on does not replay the transition: at its root it does nothing
  (Search still focuses its field); deeper in that tab it pops back to the tab root. Switching tabs saves and
  restores each tab's state (Library chips and scroll survive). Opening a detail that is already on top does not push
  it again (`launchSingleTop`). Linux: clicking the selected sidebar entry does not reload or re-animate; with a
  page opened on top it pops to the section root. Linux Home is rebuilt when shown again after 5+ minutes and has no
  plain "Stereo" title.
- **Desktop keyboard:** Space play/pause, Ctrl+Right/Left next/previous, Shift+Right/Left seek 5 s, Ctrl+Up/Down
  volume, Ctrl+L favorite; all listed in the shortcuts dialog. Covers are 8 radius on both; no greys outside the
  token table.
- **Artist images:** artists show their photo as a round avatar (the artist's `coverArt` id, e.g. `ar-<id>`, through
  `getCoverArt`, through each app's normal cover cache; small in grids and rows, larger on the artist page). The
  coloured initials circle is the placeholder while it loads and the fallback when the server has no image or only
  Navidrome's placeholder picture. Everywhere an artist appears: Artists grid, artist page, search results, genre
  top artists.
- **Linux layout at any width:** see **Desktop responsive layout**. Nothing is ever drawn outside the window, tiles
  are never cut, Library tab labels never ellipsize. The wordmark is drawn as vector paths (crisp at any scale
  factor) and lines up with the nav icons.
- **Now Playing under 720 px (desktop Narrow and Phone):** a full-window screen that mirrors Android's Now Playing
  (header, cover, title + heart, seek bar, transport, same order and spacing). Listed under **Parity** in Desktop
  responsive layout as must-match; the volume row and Up next list below the controls are the desktop's only additions.
- **Album art** is always square.
- **Album/playlist page:** cover + info header on top, full-width track list
  below, at every width (cover size per window width: Desktop responsive layout).

## Desktop responsive layout

Linux only. Mockups: the "Responsive · …" and "Player bar and panel" boards in the Stereo Style Guide canvas.
Status: **built in 0.7.0; Narrow and Phone Now Playing became a full-window Android-style screen in 0.7.1; Narrow and Phone became the Android "Mobile view" in 0.8.0** (`ui/layout.rs`, `shell::apply_layout`). "What was wrong" below describes the old code; "Findings from the build" at the end of this section records what the unsure points turned out to be.

### What was wrong (shell.rs as of 1a6e122)

- **Seven `AdwBreakpoint`s with overlapping conditions.** Only one breakpoint is ever applied to a window: the
  last one added whose condition matches. So `max-width: 860px` (added last) silently switches off
  `max-width: 1200px`, `1050px`, `900px` and `700px` below 860. The panel is hidden from 1200 down to 1051, its
  `show-sidebar` is *restored* at 1050 when the volume breakpoint takes over, and the compact bar (`max-width:
  700px`) can never apply at all. That is the "goes away, then comes back".
- **A tick callback sets `collapsed` from the dragged widths and from each other.** The nav collapses below
  `nav_width + 700` (880 to 1060 depending on the drag); the panel collapses below
  `nav_width_if_shown + panel_width + 700`. Hiding the nav changes the panel's threshold, and both call
  `set_show_sidebar(false)` on the same property the breakpoints save and restore, so the result depends on the
  history of the window, not on its size.
- **The sidebars are pinned with `min = max = dragged width`** (up to 520 px for the panel). Nothing clamps that
  to the window, so a 520 px panel in a 400 px window runs off the right edge. A window with breakpoints is also
  no longer held open by its content's minimum width, so the bar's fixed minimums (130 + 220 + 190 px) clip too.
- **`min_columns(2)` with 200 px tiles** draws two columns even when the page is 330 px wide, cutting the second.
- The overlay panel has no scrim, so it reads as a layout bug rather than a layer.

### Rules

1. **One input: the window width.** The layout class is a pure function of it. Dragged sidebar widths, the panel
   being open or closed, and the page being shown never change the class.
2. **Monotonic.** Going down the table, chrome only gets smaller or moves behind a button. Going up, it only comes
   back. No element returns at a narrower width than one where it was gone.
3. **Nothing outside the window, nothing cut.** Every class lists a width budget that fits at its lower bound.
4. **Each control and each fact is on screen once** (see Roles).

### Breakpoints

Five classes, five mutually exclusive `AdwBreakpoint`s on the `AdwApplicationWindow`, so exactly one is applied at
any width and the order they are added in does not matter. Window minimum stays `width-request 360`,
`height-request 480`.

| Class | Window width | Condition string |
|---|---|---|
| Wide | 1360 and up | `min-width: 1360px` |
| Medium | 1040 to 1359 | `min-width: 1040px and max-width: 1359px` |
| Compact | 720 to 1039 | `min-width: 720px and max-width: 1039px` |
| Narrow | 480 to 719 | `min-width: 480px and max-width: 719px` |
| Phone | 360 to 479 | `min-width: 360px and max-width: 479px` |
| Tiny | 300 to 359 | `max-width: 359px` |

**Tiny** (added after a report of cropping at about 470 px) is Phone with tighter fixed sizes: 140 px tile cells (two columns fit 300 px), a 112 px artist avatar, (Phone too) the cover stacked above the info on album, playlist and artist pages, no Time column in song tables, no minimise/maximise in the title bar, and an icon-only "New playlist" button with the AI entry kept in its "…" menu. Phone and Tiny both drop button labels to tooltips and use 12 px page margins. The window never claims more than 300 x 480 (`layout::WINDOW_MIN`); libadwaita dialogs (Preferences, About) have their own 360 px minimum and still crop below it.

| | Wide | Medium | Compact | Narrow | Phone |
|---|---|---|---|---|---|
| Nav | full, docked | full, docked | 64 px icon rail, docked | bottom tab bar (Mobile view) | same as Narrow |
| Now Playing panel | docked (context form) | overlay + scrim (context form) | overlay + scrim (context form) | full-window screen, slides up (Android layout) | same as Narrow |
| Player bar | full, volume 160 | full, volume 160 | full, volume 120 | mini player above the tab bar, only while something is loaded | same, no Previous |
| Header | sidebar, back, forward, tabs | same | same | Android back arrow (only when deeper), page title (Library, Search) or wordmark (Home), main menu | same as Narrow |
| Library tabs | in the header | in the header | in the header | own row under the header, four equal segments | same as Narrow |
| Search | nav entry (Ctrl 3); the Search page has its field at the top of the content | same | same (rail icon) | same (Search tab) | same as Narrow |
| Page width | 740 and up | 740 to 1159 | 656 to 975 | 480 to 719 | 360 to 479 |
| Grid columns (216 px cells in Compact and up, 176 below) | 3 and up | 3 to 5 | 3 to 4 | 2 to 4 | 2 |
| Album/playlist cover | 240 | 240 | 200 | 160 | 128 |

Reference results at the default widths (nav 250, panel 360 open in Wide): 1440 → 4 columns, 1200 → 5, 1000 → 5,
820 → 4, 640 → 3, 400 → 2, 360 → 2. Crossing 1360 downwards the page gets *wider* (the panel undocks), which is
the only place the column count rises while shrinking.

### Navigation

- **Full** (Wide, Medium): the current sidebar. Dragged width `nav_width`, clamped to **200 to 300**, default 250.
- **Rail** (Compact; also Wide/Medium when the user chooses it): a 64 px column with the logo mark, the five
  destinations as 44 px icon buttons (tooltip = name + shortcut, selected one accent on `raised`), a hairline,
  the pinned playlists as 36 px covers (tooltip = name), and the main menu button at the bottom.
- **Drawer** (Compact only since 0.8.0): the full sidebar as an overlay, fixed **280 px**, with a scrim. Closes on
  scrim click, Esc, or choosing a destination. Narrow and Phone have no drawer: see **Mobile view**.
- **The rail is always 64 px** in Compact whatever `nav_width` was dragged to. (0.7.x bug: the logo mark's `hexpand`
  propagated to the rail box, so it shared the spare width with the page and was ~320 px at 940. The rail is
  `hexpand=false`, `halign=start`.)
- **The sidebar button / F9**: Wide and Medium toggle full ↔ rail and save it (`nav_rail`). Compact opens and closes the
  drawer (never saved); under 720 px it does nothing (the bottom tabs are the nav). The nav is therefore never
  completely gone.

### Now Playing panel

- **Docked** (Wide only). Dragged width `panel_width`, clamped to **300 to 480** and to what leaves the page 740 px:
  `panel = min(clamp(panel_width, 300, 480), window − nav − 740)`, where `nav` is the nav's current width (rail =
  64). At 1360 with a 300 px nav that is 320, so the clamp range is never empty. The saved value is not
  overwritten by the clamp; widening the window gives the user's width back.
- **Overlay** (Medium, Compact). Not resizable (no drag handle). Width `clamp(panel_width, 300, 400)`;
  the narrowest window in these classes is 720, so at least 320 px of scrim is always left to click. The scrim is
  `rgba(0,0,0,0.6)` over the page and the rail. Closes on scrim click, Esc, the panel's close button, or the
  bar's panel button.
- **Full-window screen** (Narrow, Phone; 0.7.1). Now Playing copies Android's Now Playing screen and covers the
  whole window, header and mini bar included. No scrim, no library behind it. The mini bar opens it; the
  collapse chevron, Esc and the bar's panel toggle close it. It slides up (a `GtkRevealer`, 240 ms, over the window
  and the bar). The panel widget is moved out of `panel_split` into that revealer on entering these classes and back on
  leaving them; `panel_split.show-sidebar` stays the one open/closed bit. Layout, top to bottom, 24 px side
  padding (Android 24dp), a centred column of at most 520 px on wider windows: header (collapse chevron left, centred
  "PLAYING FROM <playlist/mix/radio/artist/album>", "…" menu right), square cover, title (22 px / 700, one line) with the favorite on its right and the artist
  under it, the shared seek bar with elapsed / format line / total *under* it, the transport row (shuffle, previous
  48, **56 px white play circle** (the same in lyrics mode), next 48, repeat, spread edge to edge), then the desktop-only volume row (same
  geometry as the seek bar) as part of the control block, then a compact Queue list. Android has the Queue sub-view
  (bottom label on Now Playing) instead; see the shared Queue bullet. The cover is `min(column − 48, height − 350)`, never under 96, so
  the whole control block is on screen at 360 x 480 and the queue is a scroll away.
- **Toggle and memory.** One saved boolean, `panel_open` (default true), meaning "docked panel shown in Wide".
  The bar's panel button flips it in Wide. In every other class the panel is transient: the button opens and
  closes it and nothing is saved. On every class change, transient overlays (panel and drawer) close; on entering
  Wide the panel is shown iff `panel_open`.
- **Nothing inside the panel clips, at any width from 300.** 16 px side padding. Header: label (ellipsizes) +
  menu + close, the two buttons fixed at the right. Art: a square, side = `min(inner width, panel height − 376)`
  in the context form and `min(inner width, panel height − 350)` in the full-screen form, never under 96, centred; so
  at least four Up next rows (context) or the whole control block (player) stay visible. Title: one line,
  ellipsized, the favorite fixed at its right. Up next header: the label ellipsizes ("UP NEXT · 58 SONGS · 3 H
  0 MIN" may shorten), **Clear never does**. Queue rows: 48 px thumb, title and artist ellipsize, duration is a
  fixed right-aligned tabular column inside the padding. The panel's minimum content width must measure 280 px
  or less (every label `width_chars(1)` + ellipsize), so the widget can never ask for more than it is given.
- **Short windows.** Below the header everything scrolls as one column when it does not fit (as today).

### Roles: player bar, Now Playing panel, mini player

Other players for reference: Spotify keeps all controls in a bottom bar and uses the right pane for the big
cover, artist info and queue; Apple Music keeps controls and volume in one strip and its side pane is only the
"Playing Next" list; Amberol has no bar, one player column and a pure queue sidebar; GNOME Music has a bar only,
with no volume and no pane. Stereo's call:

- **Player bar = the controls.** Always on screen at 720 px and up, identical whether the panel is open or not.
  The only place for transport, seek, volume and favorite, and the short answer to "what is playing" (cover,
  title, artist).
- **Now Playing panel = the context.** The big cover, the album and year, the format line, and the Up next
  queue. In its **context form** (Wide, Medium, Compact, where the full bar is visible) it has **no controls, no
  title heading, no artist line and no favorite**; the playing song is the highlighted first queue row. Today
  the title, artist and cover each appear three times with the panel open (bar, panel heading, queue row).
- **Under 720 px the bar cannot hold the controls**, so the roles swap the way Android does it: the bar becomes
  the mini player (cover, title, artist, play, next, 2 px progress line; tapping it opens Now Playing) and the panel
  takes its **player form**, a full-window screen that mirrors Android's Now Playing (see "Full-window screen"
  above) plus a volume row and Up next. It covers the bar, so the controls are on screen once.
- **Mini player window** (Ctrl+M): unchanged. A separate, fixed 360 x 360 always-on-top window. It is not a
  breakpoint; the main window never turns into it by being resized.

**Bar, full form** (Wide, Medium, Compact). One card, 80 px high (8 px side margins, 4 px above and below), laid
out on **two rows shared by all three clusters**: row A 32 px, 4 px gap, row B 24 px.

| | Left (identity) | Centre (max 560 px) | Right |
|---|---|---|---|
| Row A | title (15 px / 500), favorite heart right after it | shuffle, previous, play/pause (plain glyph), next, repeat | mini player button, panel button |
| Row B | artist (12 px, secondary) | elapsed, **seek bar**, total | mute button (speaker icon), **volume slider** |

The 56 px cover spans both rows at the far left. Seek and volume are the same `Slider` geometry (10 px bar, 4x24
thumb, 4 px gaps) on the same baseline; the volume slider is 160 px wide (120 in Compact). Left and right
clusters get equal width (`GtkCenterBox`) so the centre is truly centred. Minimums, which fit Compact's 720 px
lower bound (684 px inside the card): left 204, centre 252, right 148, two 16 px gaps = 636.

**Bar, compact form** (Narrow, Phone). One card, 56 px high: 44 px cover (Android's), title over artist (both ellipsize),
previous (Narrow only), play/pause, next, and the 2 px progress line along the bottom edge. Minimum 312 px,
which fits the 360 px window.

**Parity.** The shared seek bar spec does not change, so Android changes nothing. **Must match (since 0.7.1):** the
desktop Now Playing under 720 px intentionally mirrors Android's `NowPlayingScreen.kt`: header order (collapse chevron,
centred context, extra action), square cover under the header, title and artist with the heart on the right, seek bar
with elapsed / format / total beneath it, the five-button transport with the big white play circle, 24 px padding and
20 px between blocks. Change one and change the other in the same round. Desktop-only additions: the volume row and the
Queue list below the controls (Android shows the same list as a sub-view). Known differences: the header menu
holds Add to playlist, Go to album and Go to artist, as on Android; there is no
swipe-down-to-close or cover swipe-to-skip; the cover shrinks on short windows (Android's does too, by weight). The
compact bar is the Android mini player. **Must match (since 0.8.0):** the desktop Mobile view (see below) mirrors
Android's shell: tab order, icons, labels, active style, height, mini player placement, back affordance, tab reselect.

### Mobile view (0.8.0, under 720 px)

Narrow and Phone are the Android app's layout (`MainShell.kt`):

- **Bottom navigation** (`ui/tabbar.rs`): Home, Library, Search, Playlists, Radio; the same line icons (Android
  `StereoIcons` path data, 24 px), 12 px labels, an 80 px bar on `#000`, selected tab in the accent colour, no
  indicator pill (Android's `indicatorColor` is transparent). Reselecting the current tab does nothing at its root and
  pops to the root when deeper (shared tab-reselect rule). Pinned playlists are not in a drawer: all playlists live
  on the Playlists tab.
- **Mini player** directly above the tab bar: 10 px radius card on `raised`, 44 px cover, title over artist, play,
  next (Previous in Narrow), 2 px progress line. It exists only while a queue is loaded.
- **Header**: no icon row. Back arrow (Android `StereoIcons.Back`) only when a page is open on top; root pages show
  their title (Library 28 px bold with the tab row, Search; Playlists and Radio carry their own; Home the wordmark);
  main menu on the right (Android's gear). No sidebar button, no forward button, no drawer.
- **Now Playing** from the mini player is the full-window screen of 0.7.1 and covers the tab bar.
- **Library Albums/Songs/Genres controls** drop their "Albums 25" title and the "Show"/"Sort" captions under 720 px
  (the window used to be pushed to 488 px wide).
- **Overlay rule:** any full-size child added with `add_overlay` must be `set_can_target(false)` while hidden or
  closed. `STEREO_SHOTS_STEPS=13,14` prints each overlay child's visibility and `can_target` (closed: no full-size
  child targetable; open: only the Now Playing screen).

Known differences from Android: the window title buttons stay in the header (a desktop window); the mini player keeps
Next/Previous buttons (Android uses swipe); no pager transition between tabs; the Library title row is the Linux
tab row, not Android's chips.

### Type scale (0.8.0)

Small secondary text was 12 px and is now larger: time columns and `.caption` 14 px, mini/bar artist and sidebar
hints 13 px, "now" pill and ON AIR 13 px; table column headers stay 12.5 px small caps; bottom tab labels stay 12 px
(Android `labelMedium`). Body 15, section title 18, page title 26 (20 in Mobile view). **Android follow-up (done in
0.10.0, see below):** Android's duration and caption text is 12 sp (`fontSize = 12.sp` in lists and tiles); raise it to
match in a later Android round. **Done in Android 0.10.0:** durations and caption text (`bodySmall` and every 12 sp
text) are 14 sp, the bar/mini artist lines 13 sp, ON AIR 13 sp; tab labels (12 sp) and the 11 sp small-caps labels
stay. The last two stragglers (the lyrics credit and the stats change line) now use `bodySmall` too.

### Page action buttons

Icon-only buttons beside the Play pill (shuffle, favorite, "...", pin, delete) are true circles, 46 x 46, the pill's
height (`.page-actions button.circular`). **Android (0.10.0):** the same on its album, playlist, mix and artist
pages: shuffle, download and save-as-playlist are 56 dp circles on `raised`, the height of the round Play button
(`StereoIconButton(circle = true)`, `ActionCircleSize`). Android's "⋮" sits in the page's top corner, not beside Play,
and stays a plain icon.

### Content

- **Tile grids** (artists, albums, playlists; Linux). A cell, gap included, is **216 px minimum** in Compact and wider
  (176 in Narrow and Phone, so two columns still fit a 360 px page), all cells equal, stretching to fill the row.
  Every cell carries a 6 px margin, so there is a **12 px gap** between tiles (and between genre cards; the old
  edge-to-edge genre cards showed the background as a diamond where four rounded corners met). Columns =
  `max(2, floor((page width - 8) / cell minimum))`. Album and playlist covers fill the tile (cell - 12 - 16); the artist
  avatar is a fixed 176 px circle (144 in Narrow and Phone). Names ellipsize inside the cell. Genre cards: 220 px
  minimum, at least one column.
- **Grid / list toggle** (Linux and Android). Library Artists and Albums have a grid | list switch in the header
  row; the choice is remembered per view (Linux `config.library_view`, Android `UiPrefs`). Album list rows: 56 px
  cover, title, "artist . year"; artist rows: 56 px round photo, name, album count. Android grids: albums fill
  `Adaptive(150 dp)` (two columns, about 160 dp wide, on a 360 dp phone), artists `Adaptive(128 dp)` with a 120 dp
  avatar (two columns on a phone, was three at 100 dp), 12 dp between albums and genre cards, 8 dp between artists.
- **Library tabs** never ellipsize and never clip. Wide, Medium, Compact: in the header (the four labels need
  about 340 px; header budget at the 656 px minimum page is 3 buttons + tabs ≈ 470). Narrow, Phone:
  a second top bar under the header, four equal-width segments (78 px each at 360).
- **Search.** A fifth nav entry (Home, Library, Search, Playlists, Radio; Ctrl 1 to 5), the same as the Android
  tab. Selecting it (or Ctrl+K / Ctrl+F) opens the Search page with its field focused at the top of the content,
  in a 720 px clamp; Esc clears the query. The header has no search field or icon at any width. The 740 px page
  minimum is kept (it now has spare room in the header).
- **Header, Narrow and Phone:** menu button (opens the drawer), back when there is somewhere to go back to, the
  page title or breadcrumb (ellipsizes). Forward is keyboard-only (Alt+Right) here.
- **Album/playlist header.** Cover left, info right at every width (shared rule). Cover 240 / 240 / 200 / 160 /
  128 by class. The title wraps to two lines, then ellipsizes; 26 px in Wide to Compact, 20 px in Narrow and
  Phone. Play and Shuffle are always visible; in Narrow and Phone the other actions go into the "…" menu. The
  track list's album column follows the existing 700 px rule.

### Implementation plan

Widget tree after the change (names are the `shell.rs` locals):

```text
AdwApplicationWindow            width-request 360, height-request 480, five AdwBreakpoints
└─ root (vertical GtkBox)
   ├─ split: AdwOverlaySplitView               sidebar = the full nav
   │  └─ content: GtkOverlay                   overlay child = nav scrim
   │     └─ panel_split: AdwOverlaySplitView   sidebar-position end, sidebar = the panel
   │        └─ content: GtkOverlay             overlay child = panel scrim
   │           └─ horizontal GtkBox: rail (64 px) + AdwToolbarView (header, tab row, content_nav)
   └─ bar: GtkStack with the "full" and "compact" bars
```

- **New `ui/layout.rs`**: `enum Class { Wide, Medium, Compact, Narrow, Phone }`, `Class::for_width(i32)`, the
  constants above, and two pure functions, `nav_width(class, saved, rail) -> i32` and
  `panel_width(class, saved, window, nav) -> i32`. Unit tests: `for_width` is monotonic over 360..2600 and matches
  the table at each boundary (1360/1359, 1040/1039, 720/719, 480/479); `panel_width` never exceeds
  `window − nav − 740` in Wide nor the window in any class, for every saved width in 0..2000.
- **`shell::build`, breakpoint block: delete all of it** (the seven `adw::Breakpoint`s, the whole
  `add_tick_callback` collapse logic, and `PAGE_MIN`). Replace it with five breakpoints built from the condition
  strings above. They carry no setters; each `connect_apply` calls one function, `apply_layout(app, class)`.
  Because the five conditions cover every width, `unapply` is not used. Call `apply_layout` once at startup with
  `Class::for_width(default width)`.
- **`apply_layout(app, class)`** (new, the only place layout state is set): stores the class on `App`; swaps a
  CSS class on the window (`w-wide`, `w-medium`, `w-compact`, `w-narrow`, `w-phone`) for the sizes that live in
  style.css (album cover, title size); sets `split.collapsed` (true unless the nav is full and docked) and
  `rail.visible`; sets `panel_split.collapsed` (true except in Wide); closes both overlays, then shows the panel
  iff `Wide && panel_open`; sets both sidebars' `min-sidebar-width = max-sidebar-width` from `layout.rs`; picks
  the bar stack child and the volume width; moves the tabs between the header and the tab row; tells the panel which form to show.
- **Narrow and Phone Now Playing (0.7.1 replaced the full-page panel below):** the panel moves into a slide-up
  `GtkRevealer` over the whole window (see "Full-window screen"). The note below is how 0.7.0 did Phone only.
- **Phone full-page panel (0.7.0):** set `sidebar-width-fraction` to 1.0 with `min-sidebar-width` 280 and
  `max-sidebar-width` 480, so the sidebar is the window width without tracking it. If the fraction is ignored
  while collapsed, set min = max to the window width from the width handler below instead.
- **One width handler** (`window.connect_default_width_notify`, or a tick callback reduced to this): re-run the
  two `layout.rs` width functions and set the sidebar widths. It never touches `collapsed` or `show-sidebar`.
- **`resizable()`**: keep, but clamp through `layout.rs` (nav 200 to 300, panel 300 to 480 and the page floor),
  hide the handle whenever its split is collapsed, and save the unclamped drag result. `NAV_MIN/MAX`,
  `PANEL_MIN/MAX` move to `layout.rs` with the new values.
- **Scrims:** `AdwOverlaySplitView` showed no dimming in the owner's screenshots. Add the two `GtkOverlay` scrims
  (a box with `background: rgba(0,0,0,.6)`, visible while its split is collapsed and showing, click closes).
  If libadwaita 1.8 turns out to dim by itself, drop ours rather than stack two.
- **`toggle_sidebar` and the header button**: implement the Navigation rules (full ↔ rail saved in Wide/Medium,
  drawer elsewhere). Remove the bidirectional `show-sidebar` ↔ toggle-button bindings; the buttons call functions
  and reflect state one way. The hidden header `panel_toggle` goes.
- **New rail** (in `shell.rs` or `ui/rail.rs`): mirrors `list` selection and `refresh_pinned`.
- **`bottombar.rs`**: rebuild as the two-row grid and add the compact bar as a second stack child; drop
  `hide_when_compact` and the `ProgressBar` visibility swap; add the favorite. `transport.rs`: `volume()` uses
  `Slider::new("Volume", 10.0, 4.0, 24.0, …)`; expose the button row and the seek row separately so the panel's
  player form can build its own; the speaker icon becomes a mute button.
- **`panel.rs`**: two forms in one widget (a stack or visibility groups): context (cover, album · year, format,
  queue) and player (adds title, favorite, artist · album, seek, transport, volume). Art in a frame that applies
  the height cap. (0.7.1: the bar is no longer hidden; the full-window screen covers it.)
- **`lists.rs`**: cells 176 px minimum and `halign Fill` instead of `size_request(200)` + `halign Start`; avatar
  144; `GtkGridView` decides the column count from the cell's *natural* width unless `hscroll-policy` is
  `Minimum`, so set that (or make natural = minimum) and confirm the counts in the table. **`pages.rs`**:
  `page_header` cover size from the window CSS class instead of `art::cover(240)`'s size request.
- **`config.rs`**: add `panel_open: Option<bool>` and `nav_rail: Option<bool>`.
- **`devshot.rs`**: add `STEREO_SHOTS_NAV=open`, keep `STEREO_SHOTS_PANEL`.

### Findings from the build (0.7.0, libadwaita 1.10 / GTK 4.24 on the dev box)

The four "unsure" points, each tested headless on the dev box:

- **`AdwOverlaySplitView` does not dim when collapsed.** With our scrims switched off the page behind an
  overlay panel or the drawer is fully bright at 1200, 1000, 640 and 360. The two `GtkOverlay` scrims stay.
- **`sidebar-width-fraction` 1.0 works while collapsed.** With fraction 1.0, min 280, max 480 the Phone panel fills
  the window at 360 and 400 with no width tracking, so that is what Phone uses. Other classes pin min = max to the
  clamped width (and reset the fraction to 0.25).
- **`GtkGridView` column count** follows `floor(width / cell minimum)` once the cells are `halign Fill` with a
  176 px size request and the label's natural width kept at one character (`width_chars(1)` + `max_width_chars(1)`;
  otherwise a long name widens its cell and the count drops). `hscroll-policy` did not need changing. Measured
  counts match the table: 1920 → 9 (page 1670), 1360 → 6, 1200 → 5, 1000 → 5, 820 → 4, 640 → 3, 480/400/360 → 2.
- **`default-width` notifies on a programmatic resize** (about one notify per 20 px step in the 1920 → 360
  sweep), but a user dragging the window edge is not something a headless run can do, so the width handler is a
  tick callback that compares `window.width()`; it only re-runs `apply_layout` when the class changes, and the
  widths of the sidebars. It never touches `collapsed` or `show-sidebar`. The sweep logs a class sequence of
  Wide, Medium, Compact, Narrow, Phone and never goes back up.

Traps found on the way:

- **A `GtkStack` is homogeneous by default**, so hidden pages count towards its minimum width. The old tab
  stack, the load-state stack and the bar stack each carried a hidden 488 to 716 px page, which made the window
  ask for 488 px at 360 and clipped the right edge. All three are now `hhomogeneous(false)`.
- **An ellipsized label with `halign Start` gets only its natural width**, which ignores CSS letter-spacing, so
  the caption truncated with room to spare. Panel labels use `halign Fill`.
- **The album track table asked for 453 px** (title 160 + plays 70 + three fixed columns). Title minimum is now 96, the Plays column is hidden
  in Narrow and Phone, and the Play pill loses side padding there so Play, Shuffle and the menu fit beside the 128 px cover.
- **A `GtkAspectFrame` shrinks its height to nothing** when the column is short; the cover now also gets a height
  request of its side (96 minimum), and the panel scrolls instead.
- Revealing the current queue row must not scroll the whole panel (it hid the cover); the outer scroll position
  is restored after `scroll_to`.

Deviations from the spec above: Search is a nav entry (owner's change, Ctrl 1 to 5); the 740 px page minimum
is kept although the search field no longer needs room in the header; Space is handled in a capture-phase key
controller (it toggles playback unless a text field has focus).

**Screenshots to take** (Library › Artists with a song playing, then one album page), headless on the dev box:

- Panel closed at 1920, 1440, 1360, 1359, 1200, 1040, 1039, 1000, 820, 720, 719, 640, 480, 479, 400, 360.
- Panel open at 1440, 1360, 1200, 1000, 720, 640, 480, 400, 360.
- Drawer open at 1000, 640, 360.
- Dragged extremes (config `nav_width` 300 and 360, `panel_width` 480 and 520) with the panel open at 1360, 1440 and 640.
- Height 480 at widths 360 and 1440, panel open.
- Pass: in every shot the window's right edge shows the panel's close button, Clear, the bar's last button and
  whole tiles; and a sweep from 1920 down to 360 in 20 px steps logs a class sequence that never goes back up.

## Screens

### Now Playing (full screen)

- Large album cover (8dp radius).
- Title / artist (22 sp / 700), scrubber on the `track` color with accent progress.
- Controls: previous, play/pause (white circle, 56 dp), next; shuffle and repeat toggles. They are anchored to the
  bottom and never move, whether the cover or the lyrics are showing (see Lyrics (shared) > View).
- Bottom row: plain text labels Lyrics (left) and Queue (right), sleep-timer status (middle); they switch the view (see Lyrics (shared) > View).
- Swipe down or back collapses to the mini player (back first returns from a sub-view to Main).

### Home

- **Recently played** — album covers from `getAlbumList2(type=recent)`.
- **Recently added** — from `getAlbumList2(type=newest)`.
- Both are shelves (see "Shelves (Home and Discover)" below): wrapping grids, not scrolling rows.
- Cover art via the `getCoverArt` endpoint.

- **Mixes (both; desktop 0.9.0, ported from Android's `MixRecipes`/`MixRepository`).** Home sections in order:
  Jump back in, **Made for you** (Daily Mix 1-3 as genre tiles, Rediscover, Deep cuts as cover tiles, then an "All mixes" button),
  Recently added (the desktop also keeps its Random albums row after it). The Mixes page and a mix page (cover,
  description, Play, Shuffle, "Save as playlist", "New mix", song list) use Android's titles and wording; saved
  playlists are named "<name> · <Mon d>". Same recipes and rules; the shuffle uses a different generator on the
  desktop (SplitMix64), so the same day's mix shares its shape but not necessarily every song. The desktop mix
  page has no "Playing from" header (it does not track the source), and hides the save circle in Narrow/Phone
  (the "…" menu has it).
- **Daily Mixes (both, up to six).** The Mixes page shows up to six Daily Mixes in rows of three (colours
  cycle through six swatches); Home keeps three plus three from your history. Which genres (`DailyGenres.kt` / `daily_genres.rs`):
  raw tags are merged first, then picked for variety. Merging: with the cleaned genres (stereo-radio `/v1/genres`, read from
  the disk cache; Android also tries a quick refresh) a tag is its canonical genre; without them tags merge by words (case,
  "&"/"and", hyphens) and a tag that contains another played tag as a whole word joins it ("punk rock" under "punk"). A mix
  draws random songs from up to four of its member tags. Picking: up to four genres from your frequent albums (most albums
  first, ties A-Z), at most two per family; then library genres you play less with at least 40 songs, always from the family
  with the fewest mixes so far, chosen by the day's seed (stable for the day). Fewer than six is fine for a small library.
  **Daily Mix tile (both, Home and the Mixes page):** the genre is the headline, bottom-left on the coloured square:
  bold, `TextPrimary`, Title Case ("Hip Hop", "Punk Rock"), up to two lines then an ellipsis, with the mix number as a
  small gold (`Accent`) bold figure above it. No caption under the Mixes-page tile, and "Daily Mix N" is never shown on a
  tile (Home keeps its description line). The mix screen header, the tooltip and the accessibility label keep it:
  "Daily Mix 1, Country".
- **Desktop vs Android sleep timer, remaining differences:** the desktop's submenu sits in the Now Playing "…"
  menu of both the panel and the Mobile view, also for radio DJ tracks; it does not show the time left. At the
  end of a song both pause with the next song loaded and not playing.

### Artists

- A–Z index; sections headed by letter, artists sorted alphabetically.
- Data from `getArtists` (`artists.index[].artist[]` with `id`, `name`,
  `albumCount`, `coverArt`).
- Tapping an artist opens their albums via `getArtist(id)` / `getAlbum(id)`.

### Search

- On Linux the field is at the top of the Search page (a nav entry), not in the header. Results from
  `search3(query)` grouped by artists / albums / songs.

### Playlists

- List of playlists from `getPlaylists`; opening one uses `getPlaylist(id)`.
- Per-playlist **download toggle** (offline via WorkManager).
- **Storage bar** showing used vs. available space for downloads.
- Scrobbling playback via `scrobble(id)`.
## Selection, artist menus and skipping (desktop 0.10.0, Android same round)

### Desktop click model (Compact and up, 720 px and wider)

- A single click on an album or artist **opens** it (Justin 12-08: selecting on click was the wrong call). A single
  click on a song selects it; double-click or Enter plays it. Ctrl+click toggles, Shift+click selects a range, Ctrl+A selects all, Esc clears, and dragging on empty
  space rubber-bands. These are GTK `MultiSelection` behaviours on the grids, lists and the track table.
- Hover play button on album and artist tiles (plays the whole thing), and a play button over the thumbnail or
  number of a song row. Hidden in the Mobile view, where **tap = act** as before and nothing stays selected.
- Right-click on any song, album or artist opens the same menu as its three-dot button.
- One shared selection bar sits above the player bar: count, Play, Shuffle, Play next, Add to queue, Add to
  playlist, Favorite (wording flips to Remove when all are already favorites), Clear. Only one list holds the
  selection at a time; it clears on page change, tab change and size-class change.
- Albums and artists expand to tracks when acted on: albums by year **oldest first** (undated last, ties by name),
  tracks in disc then track order. Albums are fetched concurrently off the UI thread.

### Artist and album menus (both apps)

- Artist three-dot menu on the artist page header and on every artist tile or row in the Artists list. Items: Play,
  Shuffle, Play next, Add to queue, Add to playlist, Favorite, and Go to artist (list only). The album menu has the
  same set (Go to artist instead of Favorite-less variants). The artist header also gets Play and Shuffle buttons
  styled like the album header.
- **Start radio** (artist, album and playlist menus): see "Artist Radio (shared)" below for the server contract. The apps
  that have not built the menu item yet show no placeholder.
- Android: the selection bar shows Play, a queue menu, Add to playlist, and a three-dot with Shuffle, Favorite and
  Select all. Multi-select now also covers artists: on the Android artist grid a long-press opens the artist menu (Play, Shuffle, Start radio, queue, playlist, favorite, Go to artist, **Select**) and Select starts multi-select; grid tiles carry no overlaid three-dot (list rows keep theirs). The grid is 3 columns on a phone (about 104 dp cells, the round avatar fills its cell; more columns on wider screens). The A–Z strip is 27 equal slots over its measured height, the letter comes from the finger's y, a bubble and a light haptic tick follow it, and when the strip is too short for 27 letters it draws every other letter with dots between. Android selected rows keep exactly the height and
  layout of unselected rows: the check mark replaces the track number or thumbnail in the same slot, the three-dot
  slot is kept as a spacer, and only a subtle background tint marks the row (this fixed rows growing about 70%
  taller with the title shifted right).
- Remaining differences: Android is long-press to select (no Ctrl, Shift or rubber-band) and has no hover or
  right-click; the desktop bar has six icon buttons where Android groups Shuffle and Favorite into a menu; Android
  album tiles in Library, Home and Genre keep long-press-to-playlist without a three-dot.

### Album column in the Mobile view (desktop)

The Album column of song lists is shown only when the size class is Compact or wider and, for a list in a nested
scroller, that scroller is at least 700 px wide (or not measured yet). It used to key off the scroller's page size,
which collapsed the Title column to one letter at 400 px on mix and playlist pages.

### Skipping always plays (both apps)

When paused, Next, Previous, or a swipe to another song **starts playback**. Previous within the first 3 seconds
goes to the earlier song and plays it; after that it restarts the current song and plays it (at the first song it
restarts). Next at the end of the queue with repeat off does nothing and stays paused.
- Desktop: `Player::next` and `Player::prev` are the single entry point for the buttons, Ctrl+Right/Left, MPRIS and
  media keys. The decision is the pure `prev_action`, unit-tested.
- Android: `SkipPlaysPlayer` wraps the player the MediaSession exposes, so the buttons, the mini player and Now
  Playing swipes, the notification, lock screen and headset buttons all go through it. Unit-tested with a recording
  stand-in for the player.

## Stats and Wrapped (shared)

Listening statistics from the stats service (`/stereo-stats`), plus Wrapped: a year-end story and a monthly recap.
Both apps follow these rules; where a number or word is listed here it is the same on both.

### Play events

- Every listen of **2 seconds or more** is a stats event, including skips. Scrobbles are unchanged: still sent at
  50% (or the usual rule), and the two deliveries have separate sent flags.
- The event is written when the song starts, updated about every 15 s while it plays and closed at the end with a
  reason (finished, skipped, replaced, stopped, error). A listen found open on the next launch is closed as `app_closed`.
- Each event carries the device's UTC offset in minutes (negative, positive and half-hour offsets all occur); the local
  day of an event is `started_at + tz_offset_min`.
- Events go out on launch, after each song, every 5 minutes and on regaining a connection, in batches of 200. The
  server's answer lists accepted, duplicate, dropped and rejected ids: all of those are done and removed. Network
  errors, 5xx, 401, 404, 408 and 429 keep the event for a later try. The queue holds at most 2000 events.
- A "counted" play (used for the unsynced overlay only) is 30 s or more, or the whole track when it is shorter than 30 s.
  Listening time adds up every listen of 2 s or more.

### Stats page

- Opens from Home (bar-chart icon beside settings, and the "Your week" card). The card is hidden until at least one
  counted play exists. It is an ordinary page on Home's stack; the mini player stays and reselecting the Home tab
  returns to Home.
- Range chips: Week (7 days), Month (30 days, the default), Year (this calendar year so far), All time, and a calendar
  chip that opens a picker: quick ranges, a year row, the twelve months, From/To dates. Months and years before the
  first play or after today are disabled; "History starts <date>" is shown on top. The chosen range is remembered.
- Sections, in order: hero (listening time, comparison with the previous period, plays, artists, streak), activity
  chart, Top artists, Top songs, Top albums (five rows each plus "See all"), Top genres, Listening clock, Decades,
  Records and streaks, New to you, On repeat, Skips, How you listen, the Wrapped years row, and the source line.
- Top lists open in full with Plays and Time sort chips, a proportion bar, rank-change words (New, Same, Up n,
  Down n), and Load more 50 at a time. Time order needs a connection and says so when offline.
- States: early (under a week of history: only the basics and a note on where history starts), empty range (title such
  as "Nothing from November yet", with Show all time and a jump to the first day), no plays at all, and needs a
  connection when nothing is cached.
- The page opens from an offline copy of the stats pack, then asks the server; a 304 keeps the copy. The date line
  reads "Updated 2 h ago" with " - offline" when the server could not be reached. Plays still waiting to be sent are
  added to the hero for ranges that end today and the page says "3 plays not synced yet".
- The stats pack may take the server up to 2 minutes; every other call keeps the usual limit. When the pack cannot be
  fetched (no answer, or a 5xx) it is tried again after 20 seconds, 1 minute and 5 minutes while the page (or Home) is
  there, and the date line says "offline" until it works.
- **Include Spotify history** (Settings > Stats, on by default). Off, the apps send `spotify=0` with every read and all
  numbers, Wrapped included, count only what Stereo counted itself; nothing is deleted. The choice belongs to the
  device. The row only shows when the server says the history is imported and that it can leave it out
  (`coverage.spotify_switch`); an answer without `X-Stereo-Spotify: off` is not used, the app goes back to all plays.
  Each setting has its own offline copy (`stats-bundle.json`, `stats-bundle-own.json`), and changing it starts the open
  Stats page over, so numbers of one never show under the other.
- Words about the history. Off: "Stereo started counting then.", "Stereo started counting on <date>.", "Spotify history:
  off", source line "Counted by Stereo. Your Spotify history is off." On and imported: "Your history starts on <date>.",
  "Spotify history: imported <date>". Only while it is not imported do the notes say that older listening comes from it.
- Colour: data marks use accent, data mid and data high (see the token table); text never uses the data tones.

### Wrapped

- A full-screen card player: segmented progress bar, tap right or left to move, swipe, hold to pause, close button,
  8 seconds per card. With reduced motion (system animation scale off) cards do not advance by themselves and numbers
  do not count up.
- The yearly deck has 11 cards (opening, minutes, top artist, top songs, top albums, sound, clock, streaks and records,
  discoveries, how you listen, summary); the monthly recap has 4 (minutes, top artists, top songs, summary). Cards the
  data cannot fill are left out.
- "<year> Wrapped" is a pill on the Stats page and a caption on the Home card from 1 December to 15 January. The Stats
  page has a Wrapped row of finished years and a "Monthly recap" button on a finished month.
- Share: the summary card renders a 1080 x 1920 image on the device and opens the system share sheet.

### Android notes

- Everything above lives in `stats/` (client, cache, range maths, outbox) and `ui/stats`, `ui/wrapped`. The outbox is
  the existing durable `playback/pending_plays.json`, now carrying both deliveries per row; old rows read as plain
  scrobbles. The offline pack is `stats-bundle.json` in the app's files.
- Listens are recorded in the playback service (survives the screen closing); the 15 s writes use audio time.
  Disk-queue ordering is serialised through one channel.
- Item detail (artist, album or song) opens by long-pressing a row; genre rows open the library Genre page.
- Wrapped is an overlay on the shell, like Now Playing, not a route. Reduce motion reads `ANIMATOR_DURATION_SCALE`.
- The share image is drawn with the platform Canvas and shared through the FileProvider (`cache/share/`).
- The snapshot of a played song does not include year, genres or album artist (the queue does not carry them); the
  server fills these from its library copy.

## Stats and Wrapped: desktop

Linux 0.11.1. Code: `linux/src/ui/stats.rs` (page, picker, Home card), `stats_top.rs` (top lists, item page),
`wrapped.rs` (card player and share image), `stats_charts.rs` (cairo charts), `tokens.rs` (colours).

- **Entry points.** Home "Your week" card at the top of Home (hidden until the cached bundle has one counted play).
  Under 720 px (Narrow, Phone) a chart icon sits beside the main menu on Home. At 720 px and up the main menu has a
  "Stats" item (first entry, added and removed on a size-class change) and Ctrl+I opens Stats at every size; it is
  listed in the shortcuts dialog under Navigation.
- **Header chips (720 px and up).** Week / Month / Year / All time sit in the header like the Library tabs, then the
  calendar chip, then the "<year> Wrapped" pill. The calendar chip turns accent and shows its name ("Nov 2026") when a
  picked range is active. Under 720 the same chips are a row at the top of the page; the row scrolls sideways instead
  of widening the page.
- **Grid.** The sections are a masonry of 3 columns at page width 1000 px and up, 2 from 740, 1 below. Hero and the
  activity chart share the first row at 2 and 3 columns. Page width, not window width: the Now Playing panel counts.
- **Picker.** From 720 px a popover from the calendar chip; below, a bottom sheet (`adw::Dialog` in BottomSheet mode,
  scrolls past 560 px). Same content: quick ranges, a year row, 12 months with year arrows, From / To with a calendar.
  Years and months before the first play day or after today are disabled, "History starts <date>" on top.
- **Top lists and items.** "See all" pushes the list page (Plays / Time chips). Rank change is words with an arrow
  glyph. Tap opens the item in the library (songs open their album); right-click or long-press opens the item page.
- **Wrapped.** An `adw::Dialog` (Floating) with a 420 x 780 card on desktop; window-sized under 720. Segmented
  progress bar at the top, tap the left or right half to move, hold to pause, 8 s auto-advance. Left / Right /
  PageUp / PageDown / Space move, Esc closes. Prev/next buttons sit at the card edges. "Save image..." (file
  dialog) and "Copy image" (clipboard texture) sit under the card and share a 1080 x 1920 PNG rendered off-screen
  from the same cairo draw functions, the current card; nothing is uploaded.
- **Animations.** Auto-advance and the count-up are both off when GTK's `gtk-enable-animations` is false.
- **Linux-only.** No `png` feature in cairo-rs: the share image goes through `gdk::MemoryTexture` and
  `save_to_png_bytes`. No Pango in the card renderer, so card text uses cairo's toy font API (Sans) with fit and wrap
  helpers. `dataMid` #6E5822 and `dataHigh` #A98634 are data-only tones, never text.
- **Screenshots.** `STEREO_SHOTS_STEPS` 30 to 41 (Stats, scrolled, bottom, top list, picker, Wrapped cards, Home);
  `STEREO_SHOTS_RANGE` picks the range; `linux/dev/mock_stats.py` serves the big, early and empty variants.

## Lyrics (shared)

Linux 0.12.0 (Android mirrors this section; the redesign of where lyrics live and how they look landed on both builds together). Linux code: `linux/src/lyrics.rs` (LRC parser, current-line
lookup, source chain, cache; all unit tested), `lyrics_api.rs` (HTTP), `ui/lyrics.rs` (view). Test rig: `linux/dev/mock_subsonic.py`
(see its docstring) plays Navidrome and LRCLIB; `STEREO_LRCLIB_URL` moves the LRCLIB base URL (default `https://lrclib.net`).

### Sources, in this order. The first that has usable lyrics wins.

1. **Navidrome `getLyricsBySongId`** (OpenSubsonic), only if `getOpenSubsonicExtensions` lists `songLyrics` (asked once per
   server per run; a failed answer counts as "no"). Reply: `lyricsList.structuredLyrics[]`, each `{synced, offset, lang,
   displayArtist, displayTitle, line:[{start (ms), value}]}`. Pick the first entry with `synced=true` and text, else the
   first entry with text. A "synced" entry where any line lacks `start` is treated as plain. `offset` is in ms and the
   sign is not defined by the spec; we use the LRC meaning: positive = lines appear sooner, `start = start - offset`,
   floored at 0.
2. **Legacy `getLyrics?artist=&title=`**, reply `lyrics.value` (plain text). If the text carries LRC stamps it is parsed
   as synced.
3. **LRCLIB `GET /api/get`** with `track_name`, `artist_name`, `album_name` (omit when empty), `duration` (whole seconds,
   omit when unknown). 404 = no hit. Record fields used: `trackName`, `duration`, `instrumental`, `plainLyrics`,
   `syncedLyrics`.
4. **LRCLIB `GET /api/search`** with `track_name` and `artist_name` only. Keep hits whose normalised title (letters and
   digits, lower case) equals the song's, and whose duration is within 5 s when both are known; prefer synced, then the
   closest duration.

LRCLIB needs no key; every request sends `User-Agent: Stereo (https://github.com/justinmdickey/stereo)` and a 15 s timeout.
Within one record: `instrumental=true` wins (the view says "Instrumental", no lyrics), then `syncedLyrics`, then
`plainLyrics`. A record with neither text nor the flag is a miss. A server's plain lyrics beat LRCLIB's synced ones
(source order wins; no upgrade attempt). The credit "Lyrics from LRCLIB" shows only for LRCLIB results.

**Failure vs none.** Each step answers "found", "none" (API error, 404, empty, unsupported endpoint, any 4xx) or
"failed" (transport error, timeout, 5xx). A failed step moves on to the next. If nothing is found and any step failed
the result is *failed*, otherwise *none*.

### Cache

- One file per song and account: key = md5(`<server>|<user>` + `\n` + song id), in the app cache dir under `lyrics/`.
  Content: `{at (unix s), lyrics | null}` where lyrics carry the parsed lines, `synced`, `instrumental`, origin, `[length]`.
  Android may use any storage (Room or files) with the same keys and rules.
- **Found**: fresh for 30 days. **None found**: fresh for 7 days, then asked again. A fresh entry answers with no network
  request at all (offline replay). A stale entry is refreshed; if the refresh *fails* the stale entry is still shown.
- A *failed* lookup is never cached (and no entry is written); the view says "Couldn't load lyrics" and asks again the
  next time it opens.
- Lookups happen only when the Lyrics view is open for the song, never in the background for the queue.

### LRC rules (parser)

- `[mm:ss]`, `[mm:ss.x]`, `[mm:ss.xx]`, `[mm:ss.xxx]`, and `:` instead of `.` before the fraction. The fraction is a
  decimal fraction (`.5` = 500 ms, `.05` = 50 ms; digits past three are ignored). Minutes may exceed 59.
- **Several stamps before one text** (`[00:05.00][01:30.50]chorus`) make one line per stamp. Output is sorted by time;
  equal times keep file order.
- `[offset:+500]` / `[offset:-250]` in ms: positive = sooner (`start = stamp - offset`, floored at 0).
- `[length:m:ss]` is kept: from that time on no line is current.
- Other tags (`ti`, `ar`, `al`, `by`, ...) are dropped. Lines with no stamp are dropped. A stamped line with empty text is
  kept (a gap, see below). A BOM and CRLF are ignored. Enhanced word tags (`<00:12.50>`) are removed from the text.
- A text with no stamp at all is plain lyrics: lines as written, blank lines kept as paragraph gaps, blank lines at the
  start and end dropped.

### Current line

`current = last line with start <= position` (so equal times resolve to the later line); none before the first line and
none from `[length]` on. A line with empty text is a gap, not highlighted: the highlight and the centring stay on the
nearest earlier line that has text (none yet = nothing lit, list at the top).

### View (shared model, both builds)

Now Playing has two companions, **Queue** and **Lyrics**, named with those two words, side by side, reached from the
same place. On the desktop panel the album art stays; on the phone layout the art makes room for them.

| | Docked panel (desktop, 720 px and wider) | Phone layout (Android; desktop under 720 px) |
|---|---|---|
| Queue | tab under the art | text label, bottom row right; opens the Queue sub-view |
| Lyrics | tab under the art | text label, bottom row left; opens the Lyrics sub-view |
| Art while reading | full cover above the tabs | faded out; 40 dp (px) thumbnail in the header |

**Three views, one at a time (phone layout).** *Main* is the art, title/artist with the heart, seek bar, transport and the two
bottom labels. *Lyrics* and *Queue* are sub-views: the art fades and scales to top centre into a 40 dp thumbnail (6 dp
radius) in the header beside the title (16 / 600) over the artist (14, secondary); the heart is hidden; the list fills
everything between the header and the controls. Nothing slides sideways. **The controls never move:** seek bar and times, the
five-button transport (**56 dp play circle**, previous/next 48 dp with 28 dp icons, 16 above and 8 below the row) and the
bottom row sit in exactly the same place in all three views; the gap from the header to the cover is 30 and from the
transport to the labels 14. **The bottom labels are the only switch:** the active one is accent, tapping the other swaps
(crossfade, 180 ms), tapping the active one returns to Main; a swipe up on Main opens the last-used sub-view. Back, tapping
the thumbnail or title, or pulling down from the top of the list also return to Main. A fling inside the list never leaves the
sub-view; only a drag that began with the list at its top pulls the art back. Snap: from Main, more than 64 dp up or faster
than 400 dp/s opens; from a sub-view, more than 96 dp down or faster than 600 dp/s returns. Now Playing always opens on Main.

**Bottom row** (44 min height): the plain text labels **Lyrics** (left) and **Queue** (right), 14 / 600, secondary, accent
while their sub-view shows; a sleep-timer status ("12 min left", 13, accent) sits in the middle in all three views. Lyrics is
not in the ⋮ menu (Android swipe-up still opens the last sub-view).

**Tokens** (existing palette plus three lyric strengths of the one text colour, so only opacity animates):

| Token | Value | Use |
|---|---|---|
| `background` / `surface` / `raised` | `#000000` / `#0E0E0E` / `#141414` | page / panel / pill fill |
| `hairline` / `track` | `#1A1A1A` / `#262626` | dividers / pill outline, seek track |
| `text` / `secondary` / `muted` | `#F2F2F2` / `#A6A6A6` / `#8C8C8C` | |
| `accent` | `#E9B949` | things you can act on only: active Lyrics button, Current line pill, Try again, seek bar |
| `lyricNow` | `text` at 100% | the current line |
| `lyricNext` | `text` at 60% | lines not yet sung, and every line before the first one starts |
| `lyricPast` | `text` at 35% | lines already sung |

- **Lines:** one text size for synced and unsynced lyrics: **Android 20 sp on a 28 sp line, weight 700**; desktop panel tab
  17 px, full view 20 px. Left aligned, wrapping, a row has about 6 px of vertical padding. State change (past / now / next)
  eases opacity over 250 ms; size, weight and position never change, so nothing reflows. No accent on lines.
- **Synced:** gap rows (empty text) are a 16 high spacer (10 in the desktop panel tab), not lit, not tappable.
  **Anchor:** the **top of the current line sits at 30% of the list height**; scroll target = `lineTop - round(0.30 H)`
  clamped to the scroll range, with `round(0.30 H)` of padding above the first line and `round(0.70 H)` below the last. Before
  the first line starts the list is at the top and nothing is lit. The follow scroll is 450 ms ease-out-cubic (a jump on
  first paint, on track change, and when system animations are off). The content fades to the background over 32 at the
  top and 48 at the bottom.
- **Tap a line:** seek to its start, end any follow pause, follow at once. Tapping the current line restarts it.
- **Manual scroll** (drag, fling, wheel, scrollbar) pauses following for **8 s** after the last movement; the highlight keeps
  updating. While paused a **Current line** pill (36 high, `raised` fill, 1 px `track` outline, accent label 14 / 600 and an
  arrow that points up when the current line is above the anchor, down otherwise) sits bottom-centre, 14 above the list's
  bottom edge; it fades in over 180 ms with an 8 slide, out over 120 ms. Following resumes (450 ms scroll to the anchor) on a
  pill tap, a line tap, the 8 s timeout and a track change. Scrolls caused by layout changes (resize) are not manual.
- **Unsynced:** same size and weight as synced, full `text` colour, nothing lit, no tap, no pill; starts at the top (16
  padding), blank lines are 20 paragraph gaps, bottom fade only. A first row, above the lyrics, says "These lyrics aren't
  synced to the music" in `muted`, 13, with 12 below it. Scroll returns to the top on a track change.
- **States:** loading shows nothing for 300 ms (cache hits land inside it), then a 24 platform spinner, centred; content
  crossfades in over 180 ms. None, instrumental and failed are a centred column: 40 icon in `muted`, 12 gap, one line 16 / 600
  in `secondary`. None: lyrics icon, "No lyrics found" (radio DJ segments show this with no request). Instrumental: note
  icon, "Instrumental" (with the LRCLIB credit when it came from LRCLIB). Failed: lyrics icon, "Couldn't load lyrics" and a
  **Try again** text button in accent that re-runs the lookup for the current song (failures are still never cached).
- **Credit:** "Lyrics from LRCLIB", caption size (14), `muted`, 24 below the last line, only for LRCLIB results.
- **Words** (identical on both): Lyrics, Queue, Current line, Try again, No lyrics found, Instrumental, Couldn't load
  lyrics, These lyrics aren't synced to the music, Lyrics from LRCLIB.
- Track change while the view is open loads the new song's lyrics (the previous result is dropped; a late answer for an
  old song is ignored). Position updates drive the highlight.

**Desktop docked panel (context form).** Header: "Playing from ..." label, menu, close (no Lyrics pill). Under the art and
the album/format line, a tab row: the two-option switcher `Queue | Lyrics` on the left (selected label in accent), **Clear**
on the right, visible only on the Queue tab. Queue tab: caption "14 songs - 52 min" (sentence case), then the queue. Lyrics
tab: the same list without a song head. The tab choice is saved (`panel_tab`) and track changes never switch tabs; the
chosen tab keeps the 232 px minimum content height of the four-row rule. Ctrl+L selects the Lyrics tab (or toggles lyrics
mode under 720 px). **Desktop under 720 px** mirrors Android's lyrics mode element for element (thumbnail header, 56 px play
circle, bottom row; Esc returns to the cover, a second Esc closes Now Playing); its background is `#000000` like the phone,
and the fades use that colour. The desktop crossfades between the two views in 180 ms (no cover-shrink animation).

**Deliberately different:** the desktop panel shows art **and** a companion (it has the room), Android switches modes;
Android synced lines are bigger than the panel's (arm's-length reading); the cover fades into a header thumbnail on Android only
(it follows the finger); ripple versus hover fill and pointer; M3 `CircularProgressIndicator`, `TextButton`, `Surface`
versus `AdwSpinner`, `AdwStatusPage`, the tab switcher and `GtkRevealer`; swipe and system back versus Ctrl+L and Esc; the
screen stays on while synced lyrics play on Android only; the tab choice is remembered on the desktop only (Now Playing
on a phone greets with the art); the favorite heart is hidden in Android's sub-views.

### Android notes

Code: `android/.../lyrics/Lyrics.kt` (parser, chain, cache; port of `lyrics.rs`, tests in `LyricsTest.kt`), `LyricsApi.kt` (HTTP),
`ui/nowplaying/LyricsView.kt` (list, states, pill), `LyricsLogic.kt` (anchor, scroll target, follow/pause rule; `LyricsLogicTest`),
`NowPlayingScreen.kt` (layout), `LyricsSwipe.kt` (swipe maths; `LyricsSwipeTest`). Cache files: `<cacheDir>/lyrics/`. The lookup
waits 300 ms after a track change because the player publishes the new media id a beat before the new title/artist. Debug builds
can move LRCLIB with `-PlrclibUrl=http://127.0.0.1:4599/lrclib` (release builds always use lrclib.net).

- **Fade, not flight.** `subT` (0 = Main, 1 = sub-view) follows the finger and springs to an end. The big cover scales about its
  top centre (`1 - 0.8t`), moves up 38 dp and fades out by `t = 0.6`; a real 40 dp thumbnail in the header fades in from
  `t = 0.55` (`0.82 -> 1` scale). "Playing from" and the big title row fade out (`1 - 2.5t`), the compact title/artist fades in
  with the thumbnail, the pane fades and rises in (`(t - 0.3) / 0.7`, 24 dp). Swipe-to-skip on the cover is off once a sub-view
  begins to open. With system animations off it snaps.
- **Swipe:** an upward swipe on Now Playing (art area or anywhere not claimed by a child) opens the last-used sub-view following
  the finger; thresholds are in `LyricsSwipe.kt` (`settleSubOpen`, `pullsArtBack`, both unit-tested). Both lists reach the sheet
  through one nested-scroll connection that ignores fling momentum and honours only drags that began at the list's top. A
  down-swipe that began on Main still closes Now Playing. System back in a sub-view returns to Main first.
- Keeps the screen on while the Lyrics sub-view is open, the song is playing and the lyrics are synced (not for Queue).
- Sizes are sp and follow the system font scale; nothing is capped.

### Test rig

`linux/dev/mock_subsonic.py` songs of the first album: `so-1-2` synced and `so-1-1` plain (getLyricsBySongId), `so-1-3`
legacy `getLyrics` only, `so-1-4` synced from LRCLIB (also the search fallback is exercised by `so-1-6`, which misses
everywhere), `so-1-5` instrumental on LRCLIB. `MOCK_NO_SONGLYRICS=1` drops the extension. Screenshots: `STEREO_SHOTS_STEPS`
50 to 55 (`STEREO_LRCLIB_URL` must point at the mock's `/lrclib`). Android has no screenshot-test library; check lyrics mode on an emulator against this mock (`10.0.2.2` from the emulator).

## ReplayGain (shared)

Steady loudness: songs play at a similar volume. Linux 0.13 implements it (`linux/src/replaygain.rs`); Android should mirror
these rules exactly so the two apps sound the same. The code is a pure function; everything below is covered by its unit tests.

### Setting

- **Mode**: Off, Track, Album. Default **Off** (since 12-2026: with a partly tagged library, untagged songs play louder than tagged ones, so
  the feature made volume less even). A one-time migration (settings version 1) sets every existing install to Off, even if it had saved Track
  or Album; a later choice to turn it on is kept. Linux: `rg_version` in config.json; Android: `rg_version` in the `replaygain` prefs.
- **Preamp**: -6 to +6 dB in 0.5 dB steps, default **0**. Added to a song's tagged gain.
- **Prevent clipping**: on by default.
- Stored per device. Applied to the song that is playing at once when changed.

### Where the gain comes from, in this order (first that has a gain wins)

1. The OpenSubsonic `replayGain` object on the song (Navidrome sends it for tagged songs): `trackGain`, `albumGain` (dB), `trackPeak`,
   `albumPeak` (linear, 1.0 = full scale), `baseGain` (dB, added to whichever gain is chosen), `fallbackGain` (dB).
2. The stream's own tags (`REPLAYGAIN_TRACK_GAIN`, `_ALBUM_GAIN`, `_TRACK_PEAK`, `_ALBUM_PEAK`; Opus `R128_*` on Android's player may stand
   in). A transcoded stream usually has none. These arrive a moment after the song starts, so the gain moves when they do.
3. `fallbackGain` from the server, used as it is.
4. Otherwise 0 dB.

### Which gain inside a source

- Track mode: `trackGain` (with `trackPeak`), else `albumGain` (with `albumPeak`) if there is no track gain.
- Album mode: `albumGain` (with `albumPeak`) **only while the song plays as part of its own album, in order** (the queue was started from
  that album's page or tile and shuffle is off, and the song belongs to that album); otherwise exactly Track mode. Without an album gain it
  falls back to the track gain.
- Off: 0 dB, nothing else applies.

### Arithmetic

```
gain = chosenGain + (baseGain, server source only) + preamp
if preventClipping and a peak is known:   gain = min(gain, -20 * log10(peak))
gain = clamp(gain, -60, +20) dB;  factor = 10^(gain / 20)
```

- The preamp and the clipping cap apply only to a **tagged** gain (sources 1 and 2). `fallbackGain` (source 3) and the 0 dB of source 4 are
  played as they are: untagged songs are not touched by the preamp.
- Non-finite values and a peak of 0 or less are ignored (as if absent).
- Radio DJ breaks are never adjusted.

### Android implementation

`playback/ReplayGain.kt` is the port of `replaygain.rs` (same tests, `ReplayGainTest`). The gain is applied by `GainProcessor`, an
ExoPlayer `AudioProcessor` that scales PCM (16-bit saturating, or float; a change fades over ~20 ms), because `player.volume` cannot
boost. The audio buffer holds a few hundred ms of the next song when ExoPlayer reports the item change, so `GainAudioRenderer`
switches the gain from a per-queue-item table at the first sample of the next stream, and `ReplayGainController` also sets it at the
item change, on settings, shuffle and queue changes, and when stream tags arrive. "In its own album, in order" on Android = queue
started as `PlaySource.Album`, shuffle off, every queued song has the current song's album id. Debug log: logcat tag
`STEREO_LOG_GAIN`.
- Gapless: the next song's gain is worked out ahead of time and applied when its stream starts, not when the UI notices, so the boundary
  never plays the new song at the old gain. Changing shuffle, the mode or the preamp recomputes the current song.

### Linux notes

A GStreamer `volume` element named `replaygain` sits in the playbin's `audio-filter` slot, ahead of the sink. The user's volume slider stays
on the playbin, so the two multiply. A pad probe on the filter's sink pad applies the next song's gain at stream-start while gapless is in
flight. Stream tags are read from the bus (`TrackGain`, `AlbumGain`, `TrackPeak`, `AlbumPeak`); the 89 dB reference-level tag is ignored.
`STEREO_LOG_GAIN=1` prints each applied gain. Preferences, "Steady loudness".

### Test rig

`linux/dev/mock_subsonic.py` sends `replayGain` on the first two albums: `so-1-1` full tags, `so-1-2` a hot peak (1.2, so clipping prevention
caps -0.5 dB to -1.58 dB), `so-1-3` only a `fallbackGain` of -4, `so-1-4` onward nothing; album 2 has track and album gains on every song.

## Artist Radio (shared)

Server side done in `radio/` (stereo-radio, issue #1). Both apps add a "Start radio" item to the three-dot menu of an
artist, an album and a playlist; it creates a station from that source and then plays it exactly like the existing
song/vibe radio (`/next`, `/feedback`, `/callin`, DJ segments, thumbs and skips unchanged). Offline fallback is the
apps' job (no radio without the server).

### Create

`POST /v1/stations` (same auth and Subsonic block as today):

```json
{"seed": {"type": "artist", "id": "<navidrome artist id>"}, "subsonic": {"u": "..", "t": "..", "s": ".."}}
```

`seed.type` is `"artist"`, `"album"` or `"playlist"`; `seed.id` is the Navidrome id of that item. `seed` wins over
`seed_song_id` and `vibe` (both ignored when `seed` is present). `seed_song_id` / `vibe` alone behave exactly as before.

Response 200:

```json
{"station_id": "ab12cd34ef56", "vibe": null, "title": "The Killers Radio",
 "source": {"type": "artist", "id": "ar-1", "name": "The Killers", "home_artists": ["The Killers"], "song_count": 38}}
```

`title` is `"<name> Radio"` (artist name, album title, playlist name): show it as the queue/now-playing label
("Playing from The Killers Radio"). Legacy stations return `title: null, source: null`. Errors: `404` when the artist,
album or playlist is not found or has no songs; `422` for an unknown `seed.type`. Creating can take 1 to 4 s for a big
artist (the server reads every album). `GET /v1/stations/{id}` also returns `title` and `source`.

### Playing it

Call `POST /v1/stations/{id}/next` as for any station; items are the same song and dj items. The `reason` of a song
says why it is there: `by The Killers` / `from Hot Fuss` (a song of the source itself) or `sounds like ...`,
`like The Killers` (similar artist), `rock, 2000s` (same genre and era), `more from <artist>` (album/playlist stations:
another song by one of the source's artists).

### Behaviour (server)

- **Source** = every library song of the artist (up to 40 albums), the album, or the playlist. **Home artists** = the
  artist; the album's artist (or its top artists for a compilation); a playlist's 5 most frequent artists.
- **Share:** the station opens with a source song, then roughly 1 song in 4 or 5 comes from the source (3 or 4 others in
  between), never two in a row, and none repeats until the whole source has been played (then the oldest may return, never
  one of the latest 40). DJ segments are not songs and do not count.
- **Popularity:** for artist and album stations source songs are drawn weighted by the ListenBrainz play counts the
  server already caches (most played ~7x as likely as an unknown one). No data means equal weights.
- **Neighbours** (the other 3 in 4): AudioMuse sound-alikes of three seeds per batch (rotating through the source's seed
  songs, plus liked songs), songs by similar artists (Navidrome getArtistInfo2, ListenBrainz neighbours, AudioMuse),
  songs of the same genre and era from the library, and for albums and playlists other songs by their own artists. The
  source's own artists never appear as plain neighbours, so the share stays honest. No Last.fm.
- **Steering:** thumbs up (`liked`) makes the song a seed (the latest like seeds every batch) and raises its artist;
  `skipped` / `disliked` never plays that song again, drops it as a seed, lowers its artist among neighbours and lowers
  its album-mates among source songs. Call-ins still work: asking for artists, genres or a vibe switches the station to the
  free-form radio logic (the source is dropped); "less like this" and exclusions apply either way.
- Stored per station: title, source (home artists, all source song ids, seed songs, popularity weights, similar artists,
  genres, decade). The station DB gains two nullable columns (`title`, `source`) automatically on first start; older
  databases keep working and the change is additive.

### App checklist

Artist menu (page header and list rows), album menu and playlist menu get "Start radio". The action calls the create
endpoint with the item id, replaces the queue with `/next` (count 5, then keep topping up as the current radio does),
and labels the queue with `title`. Radio queues stay read-only. Show a short error toast on 404 or when the radio server
is unreachable.

### Linux (0.14.0)

- **Menus.** "Start radio" sits right after Shuffle in the artist and album menus (artist page header and tiles/rows, album page
  header and tiles/rows, search results, right-click), and is the first entry of the playlist menu. The playlist page's "…" is
  now always visible (it used to appear only at narrow widths); it holds Start radio, plus Pin and Delete when those buttons are
  folded away. Playlist tiles got the same hover "…" and right-click menu as album tiles. A multi-selection has no Start radio
  (a station has one seed). Songs have no radio entry on the desktop yet.
- **Playing.** The station goes through the existing Radio session: `POST /v1/stations` with `seed`, then `/next` with count 5,
  then the usual top-up, feedback (`played` / `skipped`) and DJ segments. The queue is `Source::Radio { name: title }`, so Now
  Playing reads "PLAYING FROM RADIO / The Killers Radio" and the queue stays read-only. If the server sends no title the name is
  "Stereo FM".
- **Radio page.** While a seeded station is on air its header shows the title instead of "Stereo FM" and the "Tonight's vibe"
  card is hidden (a seeded station has no vibe). A seeded station does not replace the saved Stereo FM station, so "Resume last
  station" still means the vibe station.
- **Feedback.** A "Starting radio…" toast shows while the server builds the station (1 to 4 s for a big artist). A 404 gives the
  quiet toast "Nothing to build a radio from" (also when `/next` returns no songs). An unreachable server gives
  "Couldn't start radio: Could not reach the radio station"; the current queue keeps playing in both cases.
- **Test rig.** `linux/dev/mock_subsonic.py` doubles as a fake stereo-radio (seed `ar-N`, `al-N`, `pl-N`; an id ending in `-none` is
  a 404); run the app with `STEREO_RADIO_URL=http://127.0.0.1:PORT` (dev override of the radio URL). Screenshot steps 56 to 59
  (`STEREO_SHOTS_POPOVER=<name>` also saves the open menu as its own PNG).

### Android

- **Menus.** "Start radio" sits right after Shuffle in the artist menu (Library artist tiles and rows, artist page header) and the
  album page menu, and is the first entry of the playlist page menu. Library album tiles, search results and playlist list rows have
  no menu on Android, so nothing to add there. Multi-selection of artists or albums (Select albums / the selection bar) has no Start
  radio, as on Linux. Android songs have no radio entry (none existed; none added).
- **Playing.** `RadioSession.startSeeded(RadioSeed(type, id))`: `POST /v1/stations` with `seed`, `/next` count 5, then the usual
  top-up, feedback and DJ segments. The queue is `PlaySource.Radio(title)` ("PLAYING FROM RADIO / The Killers Radio", read-only
  queue). A missing title falls back to "Stereo FM". A seeded station is never saved, so "Resume last station" still means the vibe
  station.
- **Radio tab.** While a seeded station is on air the header shows its title and the "Tonight's vibe" card is hidden.
- **Feedback.** Toast "Starting radio…"; a 404 or an empty first batch gives "Nothing to build a radio from"; anything else
  "Couldn't start radio: <error>" (unreachable server: "Could not reach the radio station"). The current queue keeps playing.
- **Test rig.** The Radio station URL in Settings is the override: point it at `linux/dev/mock_subsonic.py` (adb reverse).


### Free-form picks: taste prior (radio, issue #2)

Stereo FM stations (seed song, vibe, call-in, nothing) now weight candidates by the owner's taste: plays from stereo-stats
(optional `STATS_URL` on the radio; it calls stereo-stats with the app's own Subsonic auth) and skips/likes across all stations, with lane and variety
controls. No app change and no API change. Details, evidence and before/after numbers: `radio/REPORT.md`, "Why picks were off".


## AI playlists (shared)

The user describes a playlist ("90 minutes of upbeat 2000s indie for a road trip") or starts from the playing song, gets a
**draft** made only of songs in their own Navidrome library, edits it, and saves it as a real Navidrome playlist. **Nothing is
written to Navidrome until Save.** The draft lives only in the app (memory). Both apps behave identically.

### Server contract (stereo-radio)

`POST /v1/playlists/draft`, same auth as stations (Bearer station token, or `?u=&t=&s=` checked against Navidrome) plus the
`subsonic` block in the body:

```json
{"prompt": "upbeat 2000s indie for a road trip",
 "length": {"minutes": 90},
 "seed": {"song_id": "s1"},
 "exclude_ids": ["s9"],
 "llm": {"base_url": "https://llm.example/v1", "model": "some-model", "api_key": "sk-..."},
 "subsonic": {"u": "..", "t": "..", "s": ".."}}
```

- `prompt` is optional when `seed` is given (1 to 500 characters). `length` is `{"songs": N}` (1 to 100) or `{"minutes": N}`
  (5 to 600); default 25 songs. `seed` is optional (`song_id` of a library song). `exclude_ids` is for Regenerate: the ids of the
  current draft, which the new draft avoids. `llm` is optional and is used for **this request only** (never stored, never logged,
  redacted from errors); without it the server's own model answers.
- Response 200:

```json
{"title": "Road Trip Indie", "source": "llm", "warning": null, "totalSec": 5400,
 "songs": [{"id": "s1", "title": "..", "artist": "..", "album": "..", "coverArt": "al-1", "durationSec": 201, "reason": "bright 2003 indie"}]}
```

`source` is `"llm"` or `"fallback"` (the model failed or answered nonsense, so the server built the draft from seed similarity,
the listener's taste and the prompt; `warning` then says so in one short line, keys already removed). Every id is a real library
song, no duplicates. The apps show `warning` as a one-line notice above the draft. Errors: `401` bad auth, `422` bad body (the
response never echoes the request, so the key cannot leak), `502` nothing could be built.
- The model works through tools (search by artist, genre, year or text; AudioMuse similarity; the listener's top artists and
  songs) in a bounded loop (max steps and a wall-clock limit), and may only return ids it saw in a tool result or that Navidrome
  confirms.

### Draft screen (both apps)

- **Entry points:** a "New AI playlist" button at the top of the Playlists screen, and an "AI playlist" item in the Playlists
  screen's three-dot menu. Same two actions open the same prompt screen.
- **Prompt screen:** title "AI playlist", a multi-line prompt field, length chooser (25 / 50 songs, 1 h / 2 h), a switch "Start
  from the playing song" (shown only while a song is loaded), a few example prompts as tap-to-fill chips, and a **Generate**
  button. While waiting: a spinner with "Building your playlist..." and Cancel.
- **Draft screen:** an editable name field (starts as the suggested `title`), a summary line ("24 songs, 1 h 32 min"), then the
  songs in order (cover, title, artist, the reason as a small second line). Per row: **remove** (x) and **move up / move down**
  (Android also long-press drag if cheap; the buttons are mandatory on both). Header actions: **Regenerate** (calls the endpoint
  again with the same prompt and `exclude_ids` = current ids, replaces the draft after a confirm only if the user edited it) and
  **Save**. Tapping a song row previews nothing; the draft has no playback in v1.
- **Save:** `createPlaylist(name=<name>, songId=<id>...)`; on success a toast "Saved <name>", the Playlists list refreshes and the
  new playlist opens. Save is disabled with an empty list or an empty name. A name that already exists still saves (Navidrome
  allows duplicates). A failed save keeps the draft and shows the error.
- **Failures:** radio server unreachable or `502`: error text on the prompt screen, the prompt is kept.

### Settings (both apps)

"AI playlist endpoint": **Default (Stereo radio server)** or **Custom**. Custom shows Base URL, Model and API key. Base URL and
model are plain settings; the **API key is stored encrypted** (Android: the existing `SecretCipher` Keystore pattern; Linux:
the keyring, like the password) and never logged. When Custom is chosen and complete, the draft request carries `llm`.
Switching back to Default keeps the custom fields (key included) but does not send them.

### Android

Code: `radio/AiPlaylist.kt` (request/response models, `buildDraftBody`, `DraftOps` remove/move/summary), `radio/AiPlaylistPrefs.kt`
(endpoint setting), `RadioApi.draftPlaylist`, `ui/aiplaylist/` (view model + prompt and draft screens). Tests: `AiPlaylistTest`.

- **Entry points.** "New AI playlist" button and a "AI playlist" item in the ⋮ menu on Playlists (route `ai-playlist`). The
  "Start from the playing song" switch only shows while something plays and sends `seed.song_id`.
- **Request.** Field names are exactly the contract's (`prompt`, `length:{songs|minutes}`, `seed:{song_id}`, `exclude_ids`,
  `llm:{base_url,model,api_key}`, `subsonic:{u,t,s}`); a blank prompt is omitted, `llm` is omitted unless a complete Custom
  endpoint is saved. The call has a 150 s read timeout and is cancelled with Cancel or when the screen closes.
- **Draft.** Held in the screen's view model (survives rotation, dropped on leaving). Up/down/remove edit the list; Regenerate
  asks first when the draft was edited and then sends the current song ids as `exclude_ids`. Rows are not id-keyed in the lazy
  list on purpose: with keys, moving the top row down scrolls the list and the moved row vanishes above the viewport.
  Save calls `createPlaylist` with the edited name and order, shows "Saved <name>", refreshes the list and opens the playlist.
  No drag handle (buttons only) and no preview playback in the draft.
- **Errors.** 502 "The AI service could not build a playlist", 401 sign-in text, anything else a plain network message; the
  prompt and any draft stay. The error text never contains request content, since the custom key travels in it.
- **Endpoint setting.** Settings → "AI playlist endpoint": Default (Stereo radio server) or Custom. The key is stored sealed
  with the Keystore `SecretCipher` (DataStore `ai_playlist`, alias `stereo_ai_playlist_key`); `AiEndpoint.toString` redacts it.
- **Dev rig.** `linux/dev/mock_subsonic.py` serves `POST /v1/playlists/draft` (about 12 invented songs, 1.5 s delay; a prompt
  containing "fallback" returns `source:"fallback"` with a warning, "fail" returns 502) and `GET /dev/last_draft_request`
  (what the last request carried; the key is shown only as `has_api_key`). On the emulator: set Settings → Radio station URL to
  `http://127.0.0.1:4599` and run `adb reverse tcp:4599 tcp:4599`. Debug APKs from separate docker runs are signed with
  different keys, so uninstall before `adb install` (that also clears sign-in and settings).

### Linux

- **Code.** `ai_playlist.rs` is pure and tested (request body, response, the draft's remove / move / summary, key hidden from `Debug`);
  `RadioApi::draft` posts it (150 s timeout, since the model works through tools); `ui/aiplaylist.rs` has the prompt and draft pages.
- **Entry points.** The Playlists page header has "New AI playlist" beside "New playlist", and a "..." menu with "AI playlist". Both push the
  prompt page into the content area (breadcrumb: Playlists > AI playlist > Draft playlist).
- **Prompt page.** Multi-line text view, four example chips, a Length toggle (25 songs, 50 songs, 1 h, 2 h), the "Start from the playing song"
  row (hidden when nothing is loaded), Generate. While waiting the page swaps to a spinner with "Building your playlist..." and Cancel (the
  late answer is dropped). Errors show under the form and keep the prompt.
- **Draft page.** Name entry, Regenerate, Save, the server's `warning` line, a "24 songs, 1 h 32 min" summary that follows edits, then rows
  (cover, title, artist, reason) with move up, move down and remove buttons (no drag on Linux). Regenerate sends `exclude_ids` = the current
  ids and asks "Replace your edits?" only when the draft was edited. Save calls `createPlaylist`, toasts "Saved <name>", pops back to the
  Playlists page and opens the new playlist. Nothing is sent to Navidrome before that.
- **Settings.** Preferences > "AI playlist endpoint": Default (Stereo radio server) or Custom (Base URL, Model, API key; each applied with its
  apply button). Base URL and model live in `config.json` (`ai_custom`, `ai_base_url`, `ai_model`); the API key is a Secret Service item
  (`kind = ai-playlist-api-key`), loaded only when a draft is requested. Custom with a missing field blocks the request with a message
  instead of silently falling back to Default.
- **Test rig.** `linux/dev/mock_subsonic.py` fakes the draft endpoint (see "Test rig" lines there); screenshot steps 60 to 65
  (`STEREO_SHOTS_STEPS=60,61,62,63,64,65`, `STEREO_SHOTS_AI_PROMPT=<text>` prefills the prompt) click through the real flow: Playlists page,
  prompt, draft, remove + move down, Save, Preferences with Custom. `cargo test -- --ignored ai_key` checks the keyring item.

## Settings (both apps)

One structure and one set of words on both apps, following the suite settings standard. Android is Settings (a list screen); Linux is
Preferences (an Adwaita page pushed onto the main window, with a back button; a page and not an `AdwPreferencesDialog` because
libadwaita dialogs never go narrower than about 360 px). Every setting keeps its behaviour and storage key.

**Sections, in order.** Servers, Playback, Downloads (Android only), Notifications, Stats, Appearance, About, Update (always last). Each section is a muted
caps label above one group (see "Groups"). Preferences fills the window: two columns of groups, read left then right (Servers and
Playback, then the rest), and one column at 860 px and narrower.

| Section | Items | Kind |
|---|---|---|
| Servers | Navidrome (status dot, address and user) | server row, opens the Server screen |
| | Radio (empty hides Radio, Discover, requests and AI playlists) | server row, opens the Server screen |
| | AI model: Default or Custom (Custom opens an AI Server screen) | choice |
| Playback | Wi-Fi quality + Mobile quality (Android) / Quality (Linux) | choice |
| | Loudness (Off, Track, Album) | choice |
| | Preamp; Prevent clipping | slider, toggle; greyed while Loudness is Off |
| | Buffer ahead (Off, 3, 5, 10 songs); Buffer on mobile data | choice, toggle; the toggle is greyed while Off |
| Downloads | Use mobile data | toggle |
| | Remove all downloads (second line: songs and size) | destructive, confirms |
| Notifications | Requests | toggle |
| Stats | Include Spotify history (the section only shows once the history is imported, on a server that can leave it out) | toggle |
| Appearance | Theme; Accent (eight swatches) | choice, accent row |
| About | Source; Licenses | open |
| Update | Version; Check for updates, or the newer version (release builds only) | info, action |

**Update.** The last section on the main page, never a page of its own; there is no separate About window. The second row is "Check for
updates" with "Checking…", "Up to date" or a red one-sentence error under it. While a newer version is out it becomes "X available" with
the short notes (the release text above its first `---`, at most six lines) and one button: on Android the app downloads, checks and installs
(progress in the same row), on Linux "Get" opens the release page and the package manager does the rest. Both apps read the list of releases
and take the highest version that has their own file (`stereo-<version>.apk`, `stereo-linux-<version>-<build>-x86_64.pkg.tar.zst`; the
desktop version is the one in the file name, not the tag), so a release for one platform never hides the other's. They look on start and
when Settings opens, at most every six hours; a failed automatic check is silent. No banner: while an update is out an accent dot sits on
the Settings button (Android) or the main menu button (Linux), spoken as "Settings, update available" / "Main menu, update available".

### Groups

Rows never stand bare on the page. A group is a lifted `surface` with radius 14 and a 1 px `hairline` around it and between its rows, 12 from
the page's sides on Android. A row that opens something has a chevron, unless its end already holds another button. On Linux rows lift to
`raised` on hover and `track` while pressed; on Android they ripple. On a sheet or dialog the group is `raised` with `track` lines in dark.
A button has a fill or an outline, never bare text. Android: `ui/components/Group.kt` (`RowGroup`, and `Modifier.groupItem` for lazy lists).
Linux: `widgets::row_group`, `button.line-btn` and the "Groups" part of `assets/style.css`, which draws long lists row by row.

**Server screen.** Fields, one Connect button, a status line (Connected, Can't connect, Not set, Checking...). Connect tests first and
saves only when the test passes; errors are fixed one-sentence strings. Sign out is at the bottom of the Navidrome screen. The same
screen is the first-run sign-in.

**Row vocabulary.** Toggle, Choice, Slider, Text, Open, Server, Action, Destructive, Info, Accent. Explanatory paragraphs live in the
picker or dialog, not under the row. Destructive rows are red and always ask first.

**Android code.** `ui/settings/SettingsRows.kt` (`SettingsSection` card and the row composables, plus `PickerDialog`, `EditDialog`,
`ConfirmDialog`), `ServerScreen.kt` + `ServerLogic.kt` (connect-then-save) + `ServerChecks.kt`, `SettingsScreen.kt` (the sections),
`UpdateSection.kt` (over `update/UpdateManager.kt`), `Licences.kt`. **Linux code.** `ui/prefs.rs` (one group per section from `settings_logic::SECTIONS`),
`update.rs` + `ui/updates.rs` (the check, the section, the dot), `ui/server_page.rs` (the shared Server page), `settings_logic.rs` (connect-then-save, status words).

## Discover (shared)

Helps him find music he doesn't own yet. The radio server builds shelves from what he plays, starred artists and albums, and
open data (ListenBrainz, MusicBrainz); the apps show them and can send an artist or album to Lidarr. Both apps behave identically.

### Server contract (stereo-radio)

`GET /v1/discover?u=&t=&s=` (same auth as stations). A normal open is cached (3 h) so the page is stable; `refresh=true` (or `reroll=true`)
is a re-roll: it rebuilds from a larger ranked pool by weighted sampling and down-weights what this listener was shown in the last 14 days.

```json
{"canRequest": true, "generatedAt": 1765200000, "hiddenCount": 2,
 "shelves": [{"id": "artists", "title": "Artists you might like", "kind": "artist",
   "items": [{"kind": "artist", "name": "..", "artist": "..", "mbid": "..", "year": null,
              "reason": "Because you like X and Y", "coverUrl": null, "imageUrl": "https://.../photo.jpg",
              "listenUrl": "https://listenbrainz.org/artist/<mbid>/", "requested": false}]}]}
```

Shelves in order: `artists` "Artists you might like" (up to 24; seeds are long-term top artists, recent plays, starred, spread across genre
families, each seed capped), `missing` "More from artists you have" (up to 24 albums), `new` "New releases", `wishlist` "Wishlist" (songs;
only when stats has some). A shelf with no items is absent. `imageUrl` (additive) is an artist photo (MusicBrainz url-rel -> Wikidata P18
-> Commons thumbnail, else the artist's top release-group cover from Cover Art Archive), null = letter circle; missing album `coverUrl`s are
filled from Cover Art Archive. An artist's `reason` starts "Because you like"; the apps show it small and grey under the name.
`requested: true` means Lidarr already monitors it but has no files; an item Lidarr has files for is treated as owned and never shown.

Owned test: the whole Navidrome album list is indexed; an album is owned on release-group MBID, or on artist (aliases, "The", feat., the
`artists` list) plus normalised title (case, quotes, dashes, edition/remaster/deluxe/EP/single suffixes, brackets, punctuation, & vs and).

Not interested: `POST /v1/discover/hide?u=` and `/unhide` with `{"kind": "artist"|"album", "name": "..", "artist": "..", "mbid": ".."}`;
`GET /v1/discover/hidden?u=` answers `{"items": [...]}`. Hidden artists/albums never come back until unhidden.

`POST /v1/discover/request` with `{"kind": "artist"|"album", "mbid": "..", "name": ".."}` (same auth, Bearer or `?u=&t=&s=`) answers
`{"status": "requested"}`; `503` "Lidarr not configured", `502` when Lidarr refused. Songs (the wishlist) cannot be requested.

### Screen (both apps)

- **Entry:** a "Discover" row on Home (title, one line "New artists and albums, picked from what you play", chevron), placed
  right after "Made for you". It opens the Discover page. Not a sixth nav destination.
- **Page:** title "Discover" with a refresh button (a re-roll, `refresh=true`; Android also pull-to-refresh). While loading: spinner and
  "Finding music..." (re-roll: "Finding something different..."). Artist tiles show the photo when `imageUrl` is set, and the "Because you like"
  line small and grey. **Not interested:** long-press (Android) or right-click / the ⋮ button (desktop) on a tile; it disappears at once
  (an artist's albums too). **Hidden suggestions** (button at the bottom on Android, in the header on desktop) lists them with "Show again".
  Then the shelves top to bottom (pattern: "Shelves (Home and Discover)"). Empty `shelves`:
  "Nothing to suggest yet. Play some more music and check back."
- **Tile:** the shelf tile below. Click (tap) = **Listen** (opens `listenUrl` in the system browser; no click action when null). **Request**
  is an icon button (plus) on the cover's top-right corner, always visible, hidden when `canRequest` is false and for songs. Pressing it
  shows a spinner, then a check on the accent colour with the tooltip / description "Requested". An item the server returns with
  `requested: true` starts as "Requested". A failed request reverts the button and shows a toast with the reason (503 "Lidarr isn't set up
  on the server", 502 "Lidarr couldn't take that request", other "Couldn't send the request"). Right-click (desktop) or long-press
  (Android) opens a menu with Listen and Request. The per-tile reason is gone: it is the shelf subtitle (below).
  Artist placeholder: a round tint with a big letter; an album whose image is missing or fails gets the same on a rounded square.
- **Errors:** the page call failing (server unreachable, 401, 502) shows a toast "Couldn't load Discover" and an inline
  retry button; shelves already shown are kept on a failed refresh. The radio station URL is the existing setting (both apps always fall back to the default, so there is no "none set" state).
- **Dev rig:** `linux/dev/mock_subsonic.py` fakes both endpoints (see `discover()`): five shelves of made-up names, covers from
  `/dev/cover/N.png`, requests recorded at `GET /dev/last_discover_request`, an mbid starting `ffffffff` fails with 502 and
  `eeeeeeee` with 503, `GET /dev/discover?can_request=0|1&reset=1` toggles Lidarr and clears requests.

Details both apps share: songs show the artist as the subtitle, albums `Artist · year` (just the artist without a year), artists no
subtitle; Listen links and cover URLs that are not http(s) are dropped; a failed refresh keeps the shelves and only toasts, a failed
first load shows the inline "Try again".

### Shelves (Home and Discover)

One pattern for every section of Home and Discover, both apps (v0.24). No horizontal scrolling on either page.

- **Header:** title (`section-title` / titleMedium), then a one-line dim subtitle when the section has one, then an optional action on the
  right ("All mixes"). 24 px above the header, 6-8 below, same on every section.
- **Subtitle = the shelf's reason, said once.** `Shelf.subtitle`: all items agree ("Fans of X also play them") or the reasons only differ by
  ", by Artist" (cut: "Not in your library yet") or "New from X" ("New from artists you play"); otherwise none. Tiles never repeat it.
- **Grid:** wrapping, with a shelf cell smaller than Library > Albums (Library-sized shelves felt too big, Justin 12-08). Desktop:
  `FlowBox` of fixed-width tiles, `shelf_cell(class)` (164 / 136 / 128 px) minus the 12 px `CELL_GAP`, 4 px side margin plus a 6 px cell
  margin, 2 columns minimum so nothing crops at 300 px. Android: `shelfColumns` over a 104 dp minimum cell (3 columns on a phone), 16 dp
  margin, 12 dp gaps.
- **Rows and "Show more":** a section shows `rows` rows of whatever fits the width (Home 1, Discover 2) plus a "Show more" button that expands
  it in place ("Show less" folds it). Desktop: `FlowBox` filter on the child index, the column count read from the grid's width on a tick
  callback. No separate "see all" page.
- **Tile:** cover (square; album art, mix cover, or the letter placeholder), title up to 2 lines then an ellipsis (desktop tooltip carries
  the full title and caption), one caption line only for what differs per tile ("Artist · year"; mixes: the description). Click opens; the
  context menu (right-click or long-press) has the rest.
- **Home order:** greeting, week card, Jump back in, Made for you (All mixes), Discover entry, Recently added, Random albums (desktop).
- Narrow widths: page margins 12 px in Narrow and Phone (`page_margin`), cells 176 / 140 px, so Phone gets 2 columns and Tiny 2 columns
  at 300 px.
- Code: desktop `ui/shelf.rs` (`section`, `tile`, `header`); Android `ui/components/Shelf.kt` (`Shelf`).

### Android

Code: `radio/Discover.kt` (plain Kotlin: models, null-safe parsing, `requestBody`, `showRequest`, `markRequested`, `requestError`),
`RadioApi.discover(refresh)` / `requestDiscover(item)` (u/t/s in the query), `ui/discover/` (view model + screen), route `discover` in
`MainShell`, `DiscoverRow` on Home after "Made for you" (shown even with no mixes). Tests: `DiscoverTest`.

- An item's key is `kind:mbid`; `markRequested` flips every copy on every shelf. "Requesting..." comes from the view model's in-flight
  set, "Requested" from `item.requested`; a failure clears the in-flight state (button reverts) and raises a one-shot toast field consumed by
  the screen's `LaunchedEffect`.
- Request shows only when `canRequest`, the kind is not song and the mbid is non-blank.
- Covers use Coil `SubcomposeAsyncImage` on `coverUrl` (the app's `CoverImage` takes Subsonic ids only), with the letter placeholder on no URL
  or failure.
- Rig: run the mock on a free port on the dev box (4599 may be held by an older mock without discover routes) and `adb reverse tcp:4599 tcp:<port>`;
  each rebuilt debug APK needs an uninstall and a fresh sign-in.

### Linux

Code: `discover.rs` (pure and tested: models, parsing, `subtitle`, `letter`, `tint_index` = FNV hash of the name into 8 `.dc-tint0..7`
tints, `mark_requested`, `request_error`), `RadioApi::discover` / `discover_request`, `art::url_texture` (remote image off the main thread,
disk-cached by URL hash), `ui/discover.rs` (Home row and page).

- The Home row is a flat card button after "Made for you"; the page is pushed with breadcrumb Home > Discover. Each tile sits in an
  `adw::Clamp` of the tile width: without it a loaded cover's pixel size widens every FlowBox cell (homogeneous). Listen uses
  `AppInfo::launch_default_for_uri`. The Request button is an overlay on the tile, sharing one `ReqCtl` with the context-menu item.
- Request buttons carry the tooltip "Request <name>" so devshots can click a specific tile.
- **Devshot steps 66 to 70** (`STEREO_SHOTS_STEPS=66,67,68,69,70`, mock on `STEREO_RADIO_URL`): Home row, page, after the first Request, after
  Refresh, album shelves with the failing request and its toast. For the no-Lidarr state call `GET /dev/discover?can_request=0&reset=1` first.
- Traps: `adw::ButtonContent` without an icon shows a missing-icon glyph (use `Button::set_label`); `adw::Avatar` shows two initials, so the
  letter is a tinted `Label`.

## Requests (shared)

Ask for music the library lacks, from inside Stereo, and follow it until it plays. Everything goes through the radio server, which is
the only thing that talks to Lidarr (URL and key live in its env). Both apps behave identically; the only differences are the platform
ones (bottom sheet vs dialog, notification API). Design mockups: the approved "Stereo Requests" page (invented names there as here).

### Server contract (stereo-radio `/v1/requests/*`, full table in `radio/README.md`)

Auth as Discover (`?u=&t=&s=` or Bearer). Lidarr unset: every call answers `503` "Lidarr not configured" and the apps hide all of
Requests (the `canRequest` flag on `GET /v1/discover` tells them; Search then shows no "Not in your library" section).

- `GET /v1/requests/search?q=` -> `{"artists": [{mbid, name, disambiguation, type, country, area, since, genres, hint, imageUrl, inLidarr, state}],
  "albums": [{mbid, title, artist, artistMbid, type, year, coverUrl, state}], "lidarrOk": true, "message": null}`. `state` is `library`
  (Navidrome or Lidarr has it: the apps drop these, the library section above already shows them), `requested` or `none`. `hint` is the
  one line that tells same-named artists apart ("indie rock band from Leeds · Leeds, GB · since 2014"). `lidarrOk: false` + `message` =
  Lidarr's metadata server is down and MusicBrainz answered instead.
- `GET /v1/requests/artist/{mbid}` -> the artist item plus `overview`, `message`, `albums: [{mbid, title, type: Album|EP|Single, year, coverUrl, state}]` newest first.
- `GET /v1/requests/options` -> `{rootFolders: [{path,name}], qualityProfiles: [{id,name}], metadataProfiles: [{id,name}], defaults: {rootFolderPath, qualityProfileId, metadataProfileId}}`.
- `POST /v1/requests/artist?u=` `{mbid, name, monitor: all|new|album|pick, albums: [{mbid,title}], options?}` and
  `POST /v1/requests/album?u=` `{mbid, title, artist, artistMbid?, options?}` -> `{ids: [..], created, already, lidarr: added|existing}`.
  `422` bad choice or option, `502` "Lidarr could not take that request", `503` not configured. Asking twice is harmless (`already: true`).
- `GET /v1/requests?u=&t=&s=` -> `{now, lidarrOk, message, items: [{id, kind: artist|album, mbid, name, artist, artistMbid, status, statusText,
  progress, canRetry, requestedAt, readyAt, coverUrl, albumId, albums: [{mbid,title,status,progress,navidromeId,readyAt}], albumCount, readyCount}]}`.
  `status`: `searching`, `downloading` (+ `progress` 0-100), `importing`, `ready` (imported **and** listed by Navidrome; `albumId` is its
  Navidrome id), `notfound`, `failed`, `watching` (only-new-releases requests). Show `statusText` verbatim.
- `POST /v1/requests/{id}/retry?u=` searches again. `POST /v1/requests/{id}/dismiss?u=` removes it from the list only; Lidarr is untouched.

### Words (identical on both apps)

- Search: section header **Not in your library**; footnote "Results from MusicBrainz via Lidarr."; artist rows `Artist · <hint>` with a round
  photo or letter, album rows `Album · <artist> · <year>`; a `requested` result shows a "Requested" pill instead of the +. A failing search
  call (not an empty one) shows "Couldn't reach Lidarr right now. Your library results are still shown." in that section; `message`
  from the server is shown as is, muted. Nothing found: the section is simply absent. Queries shorter than 2 characters never ask the
  server; typing is debounced 400 ms and a slower answer for an older query is dropped.
- Artist page: title = name, `hint` and type under it, round photo, `overview` (4 lines, expandable), a primary **Add artist** button,
  then sections **Albums**, **EPs**, **Singles** (a section with no items is absent), each row cover, title, year and a pill "In library" /
  "Requested" or a + button. The + opens the add sheet with **Just this album** selected.
- Add sheet (bottom sheet on Android, dialog on Linux): title "Add <artist>", "What should Stereo get?", four radio options: **All albums**
  "Everything they have released" · **Only new releases** "Nothing old, grab future albums" · **Just this album** "<title> only" (only when
  opened from an album) · **Pick albums** "Choose from the list" (shows the checklist). Default: All albums (Just this album when opened
  from an album). **More options** (collapsed) shows "Quality and folder: using your Lidarr defaults" and, expanded, three pickers Folder /
  Quality / Metadata from `/options`. Button **Add and search** ("Add" for Only new releases). On success: close, toast "Requested: <name>"
  and the page flips to Requested. Errors: 503 "Lidarr isn't set up on the server", 502 "Lidarr couldn't take that request", other
  "Couldn't send the request". Discover's + keeps its one-tap behaviour (all albums) and now also appears in the Requests list.
- Requests screen: title **Requests**, filter chips **Active** / **Ready** / **Problems** (Active = searching, downloading, importing,
  watching; Problems = notfound, failed), newest first. A row: cover (or letter), name, artist, status pill = `statusText` (accent for
  downloading with a thin progress bar, green-ish for ready, warm for problems). **Retry** button on rows with `canRetry`. Tap a ready row
  opens its album in Navidrome (artist rows: the first ready album); long-press (Android) / right-click or the x (desktop) = **Remove from list**.
  Footer: "Not found items are retried by Lidarr on its own; Retry searches again now." Empty: "Nothing requested yet. Search for an artist and
  tap + to add it." A `message` from the server ("Lidarr is not answering...") is a muted banner above the list. Refresh: pull-to-refresh /
  refresh button, plus automatic every 10 s while the screen is open and any item is active.
- Entry points (no sixth tab): Home gets a **Requests** row after Discover ("What you asked for, and where it is", count of active ones as the
  trailing text, shown only when the server can request), the Discover page has a Requests button in its header, and the desktop sidebar has a
  **Requests** entry below Radio. Search's "Not in your library" footer links to Requests.

### Alerts

Setting (Settings > Notifications, both apps): **Requests** (a notification when something you asked for can be played). On by default.
No Lidarr webhook: the apps poll `GET /v1/requests` (Android WorkManager about every 15 minutes plus once whenever the app comes to the foreground;
Linux every 3 minutes while the app runs) and the server itself follows active requests every minute. A notification is posted for each album whose
`readyAt` is later than the stored `lastAlertAt` (the server's `now` of the previous successful poll; the first poll only records it, so nothing
old floods in), then `lastAlertAt = now`. Title "Ready: <album>", text "<artist> is in your library." Actions **Play** (plays the album) and
**Open album**; tapping the notification = Open album (opens the album page, not Home). Needs the Navidrome album id from `albumId` / `albums[].navidromeId`.
Android asks for the notification permission when the setting is on (13+).

### Dev rig

`radio/tests/mock_lidarr.py` is an in-memory Lidarr (invented artists, no network) used by the radio tests through respx and by
`linux/dev/mock_lidarr.py` (HTTP). `linux/dev/run_radio_mock.py` runs the real stereo-radio over it and over `mock_subsonic.py`, seeded
with one request in each state (Salt Lines downloading 42%, Paper Lanterns searching, Quiet Engines not found, Glass Meadow and Hollow Radio ready).
Mock Lidarr dev routes: `GET /dev/finish?album=salt_lines` completes a download; the radio checks every 10 s in this rig.

## Genre map (shared)

Library > Genres has a Cards | Map toggle (graph icon in the header on Android, an icon toggle beside the count on Linux). The choice is remembered. The map is a client-side node graph of how genres overlap in the library; no server support beyond what Navidrome already returns (`getGenres`, plus the `genres` list on every album from `getAlbumList2`).

### Graph (identical on both apps)

- **Aliases and junk (before merging)**: tags are first read through an alias table: "Alt. Rock" is Alternative Rock, "Electronica" is Electronic, "Hip-Hop/Rap" is Hip hop, and common translations ("Alternatif et Indé", "Альтернативная музыка", "Musique classique", ...) become their English genre. Junk tags are dropped from the map entirely (URLs and domains, "Other", "Unknown", "Genre", empty, tags without a letter, "Should Be Public Domain"-style noise). The cards view and genre pages still list them. Both tables live in `linux/data/genre_knowledge.txt` (see Knowledge below).
- **Tag merging**: genres whose tags differ only by case, spaces, hyphens, "&"/"and" or "alt"/"alternative" are one node ("Hip-Hop", "Hip hop", "hip hop"; "Drum & Bass", "Drum and Bass"; "Alt rock", "Alternative Rock"; `genre_key`). Songs and albums are summed and the node is named after the variant with the most songs, which is the name its genre page opens.
- **Nodes**: every merged genre. Radius scales with song count. What is on screen depends on the zoom (Semantic zoom below); the old "top 60 / Show all" switch is gone.
- **Overlap signals**: albums (both genres tag the same album) and artists (an artist has albums in both; the album list already carries `artistId`, no extra fetch). Weight = Jaccard of the pooled albums + artists.
- **Edges**: a strong edge needs 2 shared albums or 2 shared artists and weight >= 0.04; each node keeps its 3 strongest. Any node that ends up with no edge is then attached to its best partner by a **weak edge** (one shared album or artist is enough), drawn thinner and fainter.
- **Knowledge links** (Genre map 3): most of a real library's loose tags sit on one or two albums of an artist with nothing else, so overlap cannot place them. A node still without an edge gets up to two weak links (weight 0.02, same faint look) from built-in knowledge, best first: (1) **name tokens**: its name contains another shown genre's whole name as a word run, the longest wins, rightmost on a tie ("Chicago Blues" to Blues, "Hardcore Hip Hop" to Hip Hop, not Hardcore); (2) the **parent table**: its parent genre if shown ("Dubstep" to Electronic), else the biggest shown sibling under the same parent ("Dubstep" to Techno when Electronic is not shown). A name the table does not list falls back to its longest known word run ("Delta Blues" gets Blues' siblings). After that each small component is tied to the biggest one by one knowledge link (so a pair that only meets itself still joins the main graph). Library overlap always wins: knowledge edges are only added where a node has none, or to tie components. Only genres nothing is known about (a made-up word) stay without an edge; they belong to the Other family and sit with it.
- **Knowledge source**: `linux/data/genre_knowledge.txt` is the single source (aliases, ~580 genres with parents, junk). `python3 tools/gen_genre_knowledge.py` generates `linux/src/genre_knowledge.rs` and `android/.../data/GenreKnowledge.kt` (both committed; `--check` verifies they are fresh). Tests on each side check the generated tables against the source file, and a fixed library has to hash to the same digest in `genre_map.rs` and `GenreMapTest.kt`, so the two ports cannot drift. A new alias or parent is one line in the text file plus a regenerate.
- **Communities**: deterministic label propagation over the kept edges, communities ranked by total songs; they no longer set the colour (the family does), only which genres light up together when the pointer is near a group; the tail and unconnected genres are not a group.
- **Layout**: ONE layout of all genres, computed up front. Fruchterman-Reingold from a start seeded with a 32-bit LCG (`x = x*1664525 + 1013904223`), each family starting in its own sector, 300 iterations, scaled so the furthest genre is at radius 1. Weak edges (overlap fallback and knowledge) pull with a softer spring (0.22 against 0.4 + weight) so a crowd of leaves does not collapse the picture. Every genre is also pulled to the current centroid of its family (spring 1.2) and repelled 2.5x harder by genres of other families, so each family is a cluster. There is no ring any more: a genre with no edge is placed by the family pull and gravity. Same input gives the same picture every time and on both platforms.
- Built off the UI thread. The album lists (artist id + tags) are fetched once per account and the graph is cached.

### Semantic zoom (families)

The default view is the big picture; zooming in adds detail. Replaces the "Show all N" checkbox.

- **Families** (`family` lines in `genre_knowledge.txt`): Rock, Electronic, Hip hop, Jazz, Metal, Punk, Pop, Folk, Country, Blues, Soul/R&B, Classical, Soundtrack, Latin, Reggae, World, Spoken word, and Other (implicit, last). A genre's family is found by walking its parents (primary first, up to 8 steps) to the first genre that starts a family; the genre itself counts, and an unlisted name is read through its longest known word run ("Chicago Blues" is Blues). Aliases are applied first. **The seam for the server pipeline**: `family_of(name, overrides)` / `familyOf(name, overrides)` is the one function; `overrides` maps `genre_key(name)` to a family name and wins over the table (an unknown family name becomes Other). `build(genres, albums, overrides)` takes the same map. Nothing fetches it yet (the later `/v1/genres/clean` response would fill it).
- **Family bubble**: at the centroid of its members' layout positions, radius from the square root of the family's songs, labelled, in a fixed per-family colour (`FAMILY_COLORS`, Other grey). Genres are drawn in their family's colour; the community colour is only used for the proximity group highlight. Bubbles are linked by aggregated edges (sum of the weights of the genre edges across the pair; each family keeps its 3 strongest links), thicker and stronger with weight.
- **Levels** (`lod_level` / `lodLevel`): 0 = bubbles only (zoom below 1.7); 1 = major genres (from 1.7); 2 = every genre (from 3.8). Hysteresis: a level is left only when the zoom is 15% below the zoom that entered it, so a view resting on a boundary does not flicker. At level 1 a genre shows if its relative size is at least `0.75 * (1.7 / zoom)^1.5` (floor 0.12), or it is one of its family's two biggest; level 2 shows all.
- **Only the area in view opens** (`lod_targets`): a family splits only when its centroid or a member is in the viewport (plus 20% margin); others stay bubbles.
- **Cross-fade**: the views keep an eased 0..1 value per family (how far it has opened) and per genre (visibility) and move them towards the targets each frame (`ease`, rate 9 per second, snapping when within 0.01); animation frames run only while something moves. A genre is drawn between its family's centroid and its own position by the family's openness (`drawn_pos`), so a bubble splits outwards from where it was and nothing jumps. A genre whose visibility has faded drops from the selection.
- **Tapping a family bubble** flies into it (0.55 s, log-interpolated zoom, centre eased): `family_focus` picks the zoom so its members fill the view, kept between 1.25x the level-1 zoom and 0.9x the level-2 zoom (so it lands on the major genres, not the deepest). On Linux hovering a bubble shows a card with a "Zoom in" button. Tapping a genre keeps its behaviour. The fit button (Linux icon, Android "Fit") flies back to zoom 1, level 0.
- **Labels**: family names are always shown at level 0 (collision avoidance still applies, they are forced); genres keep the size threshold, proximity and collision rules at every level, restricted to genres that are visible.
- Hint text: "Zoom in to see more" (Android: "Zoom in to see more, tap a bubble to dive in").

### Interaction

Drag pans, pinch (Android) or scroll wheel and pinch (Linux) zooms. First tap on a node selects it: neighbours and their edges light up, everything else dims, and a card shows name, albums, songs and related count with an Open button. A second tap on the same node, or Open, opens the genre page. (On Linux the same `open_on_click` rule as the grids applies.) Tapping empty space clears the selection.

**Labels** (shared helpers in `genre_map` / `GenreMap`: `label_threshold`, `place_labels`, `reach`, `prox_alpha`):
- Always on for nodes bigger than `0.42 / zoom^1.5` (relative size), so more names appear as you zoom in.
- Proximity: with the Linux pointer anywhere within ~120 px (times sqrt of the zoom, 90 to 180 px) of a genre, the names of the genres around it fade in by distance, and the nearest genre's community and its edges are lit while the rest dims a little. Exact hover and click keep their behaviour (select, light neighbours, second click opens) and replace the proximity look. Android has no hover: a tap on empty space within the same reach of a cluster does the same, until the next tap, pan or zoom. Linux in the touch widths behaves like Android.
- Collision avoidance: candidates are placed in priority order (selection and neighbours, then song count); each tries below, above, right, left of its node and is skipped if all overlap an earlier label. The selection's labels are always drawn.
- Devshot hooks: `STEREO_SHOTS_GENRE_NEAR=<name>` parks the pointer beside a genre, `STEREO_SHOTS_GENRE_FOCUS=<name>` pins one, `STEREO_SHOTS_GENRE_ZOOM=<scale>` starts zoomed in (with `STEREO_SHOTS_GENRE_CENTER=<family or genre>` as the centre; the detail is snapped, no animation).

### Linux

`genre_map.rs` (algorithm + tests) and `ui/genre_map_view.rs` (GtkDrawingArea, cairo).

### Android

`data/GenreMap.kt` (algorithm + tests mirroring the Rust ones) and `ui/library/GenreMapView.kt` (Compose Canvas, `GenreMapModel` view-model computing on `Dispatchers.Default`).

The mock server (`linux/dev/mock_subsonic.py`) serves a messy clustered demo library with `MOCK_GENRE_MAP=1` (~590 albums, ~265 raw tags with spelling variants, a long tail of rare genres, and since Genre map 3 about 65 one-off tags on single-album artists: sub-genres like "Chicago Blues", aliases and translations, junk such as "www.mp3-ogg.ru" and "Other", and five made-up words that stay isolated). All 264 genres are on the map.
