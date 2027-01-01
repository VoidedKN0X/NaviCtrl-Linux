# Changelog

What changed in each release of NaviCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/NaviCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.NaviCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.31 (2027-01-02)

**Fixed**

- With the phone on its side and the keyboard open there is only a low strip left for the app. The field you type in now stays in sight there in more cases, also with very large text
- Equalizer and the other sliders in Settings: a finger that goes up or down over a slider now scrolls the page. Before, it also changed the value, and the chosen equalizer setting was lost
- When a radio station sends the app on to another server, that one is no longer told the address the app came from
- A file of the app that is read at the very moment it is saved for the first time no longer counts as damaged
- A newer library for the connection with the phone's keyring, where the app keeps its keys

Tested on a PC with the phone's system and a made-up server: songs, favourites, playlists and settings, an album that plays on while the app is locked; 400 starts with and without a PIN. On a Fairphone 6: the update from 1.0.30 with a PIN, the sign-in kept, a wrong and the right PIN, five starts while locked. Not tried: a real Navidrome server.

## v1.0.30 (2027-01-01)

**Now playing**
- "Up next" was cut short after turning the phone or making the window narrower, and while the sleep timer ran. The three buttons now find room again each time: first without their icons, then below each other
- On its side, the sleep button beside the queue also says how long the timer still runs

Seen on a PC with the phone's system, with a made-up server: the page with long names in four languages, in three text sizes, on five window sizes, with and without the sleep timer; 14 pages in German and French on a screen of 360 points; 400 starts. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: the buttons

## v1.0.29 (2026-12-31)

**Fixed: a rare crash.** NaviCtrl could, rarely, close by itself while a window to save a file closed.

Nothing else in it is different to use.

Seen on a PC with the phone's system and a made-up server: a settings file saved, cancelled and replaced; a rating given, an equalizer band changed, a playlist renamed and a song shared; every page in German and French on a screen of 360 points; at rest at most 10 ms of processor time in 30 seconds. On a Fairphone 6: the update from 1.0.28 with a PIN, a wrong and the right PIN, and three fresh starts. Not tried: a real server, and the window to save a file on the phone itself. The crash was too rare to show that it is gone in the app itself.

## v1.0.28 (2026-12-31)

**Fixed:** **The small player over a list** is solid now. It let a little of what lies under it show through, so a song's title could be seen between the player's own words.

Tested on a PC with the phone's system and made-up data: the player over the song list, light and dark, in normal and double text size; the pages in a window 360 px wide in larger text, in German and French; the player left alone for 30 seconds while playing. On a Fairphone 6: the update from 1.0.27 with a PIN, a wrong and the right PIN, the player over the song list in the light look.

## v1.0.27 (2026-12-30)

**"Forgot PIN?"** now asks this phone's keyring first. When the keyring was shut and its question was closed or not answered, the accounts, downloads and played music kept on the phone were deleted, and only then it turned out that the lock couldn't go. Now nothing is deleted until the keyring is open. (Found in tests on a PC with the phone's system.)

Tested on a PC with the phone's system and made-up data: "Forgot PIN?" refused at the phone's question, with the keyring's question closed, not answered for two minutes and answered after 25 seconds, and a PIN typed meanwhile, with the app's files compared before and after; the PIN page; the pages in a window 360 px wide, in normal and larger text, in German and French; the first pages left alone for 30 seconds. On a Fairphone 6: the update from 1.0.26 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's own password prompt and fingerprint reader.

## v1.0.26 (2026-12-30)

**Turning the app lock off:** a sign-in that was saved at that very moment could be saved in the locked form and be lost, so the app asked to sign in again. What is saved while the lock goes off now stays readable, and if the lock stays on after all, everything is locked up again. (Seen in JellyCtrl on a PC with the phone's system; NaviCtrl worked the same way, but it wasn't seen there.)

**Music that hangs:** when the server stopped sending just as you moved to another place in a song, NaviCtrl could wait at that place forever. Now it says that the song couldn't be loaded and goes on to the next one. Seen on a PC with the phone's system, with a made-up server that stops sending.

**When a saved sign-in can't be read any more,** the address and your name are filled in already: only the password is missing.

**Very large text:** the hints in empty fields get smaller letters instead of being cut off, and of tabs and filters the chosen one is always in view.

**Screen readers:** the fields for signing in, searching and the settings are read out with their name.

**German, French and Dutch:** numbers are written with a comma, and German dates with their dot ("29. Dez. 2026").

Tested on a PC with the phone's system and a made-up server: 40 pages, menus and sheets, light and dark, in normal and in very large text, in English, German and French, upright and on its side, and with very long names; a sign-in saved while the app lock was being turned off, and with the lock staying on; a sign-in that can't be read any more, signed in to again; the keyring shut, refused, and opened later, with and without a PIN, and with the newer keyring service oo7, new and moved over; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; a song whose server stops sending while you move through it; 400 starts, half of them locked. On a Fairphone 6, with the same made-up server: the update from 1.0.25 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: a real Navidrome server, the phone's own password prompt and fingerprint reader.

## v1.0.25 (2026-12-30)

**Fixed: with the phone's keyring still shut, NaviCtrl 1.0.24 showed no window at all.** That is the case after a start of the phone without its password, for example unlocked by finger. Now the window is there within about 3 seconds and says that the saved sign-in can't be read yet; once the keyring is open, the sign-in and the downloads come back by themselves. Nothing you typed in the meantime is taken away.

**Fixed: with "Music on this phone", favourites, ratings and playlists could be lost.** When NaviCtrl was started while the keyring was still shut, everything you changed after that was shown but not saved, and was gone after the next start. Now NaviCtrl waits with your music until the keyring is open, and what can't be saved is no longer shown as done. The same goes for the list of downloads.

**PIN:** typed while the keyring still asks for its password, it waits for the answer and says so, instead of failing.

**On its side,** the last songs of a list, the sleep timer, the order "A to Z" and the settings of an equalizer band can be reached.

**Very large text:** titles of pages keep their words whole, "Remove all" is a button with a bin, and texts that were cut can be read to their end, among them "not encrypted" with a radio station, the server's address and what is wrong with a download.

Tested on a PC with the phone's system and a made-up server: 40 pages, menus and sheets, light and dark, in normal and in very large text, in English, German and French, upright and on its side; the keyring shut, refused, and opened after 25 seconds, with and without a PIN; music on the phone with favourites, ratings and playlists changed right after the keyring's answer and looked up after a restart; not tried by hand: a change that can't be saved, which only the app's own tests cover; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6, with the same made-up server: the update from 1.0.24 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: a real Navidrome server, the phone's own password prompt and fingerprint reader.

## v1.0.24 (2026-12-30)

A damaged picture could make the app stop responding: a cover on the server, or a picture inside a music file. It now shows the empty cover instead (seen on a PC with the phone's system, not on a phone). Large text: a long album title and the name of its artist get more lines. "Forgot PIN?" says so when your phone's password wasn't confirmed: nothing is deleted then. On its side, the page for your PIN starts at the top and goes back there after a wrong PIN, so you see "Wrong PIN".

## v1.0.23 (2026-12-29)

**Fixed: on an artist's page you can scroll with your finger on the text about the artist.** Before, the page stood still there and the text was marked instead. A tap on the text no longer marks anything or moves the page; with a mouse you can still mark and copy it. Tested on a PC with the phone's system, a finger on its screen and a made-up server, in normal and in very large text. On a Fairphone 6: the update from 1.0.22 with an app PIN, a wrong PIN, locking and unlocking, and the artist's page with its whole text open. Not tried: a real Navidrome server, a real finger on the phone.

## v1.0.22 (2026-12-29)

**Fixed: in "Up next" you can move a song with your finger.** Drag it by its handle; the list scrolls along at the top and the bottom. Before, only a mouse could do that. A swipe over the cover of the big player no longer opens the album; a tap still does. Holding a song, an album or a playlist that is half off the screen opens its menu; before, the list moved and nothing opened. What you see to the left and right of the tabs and of the small player reacts to your finger again. A search field, a question or a playlist's name stays in sight while you type on a low screen, and in very large text long menu lines are whole. The settings no longer keep old copies of the page in memory: after going back to them 24 times that was 1.6 MB before, now nothing. Tested on a PC with the phone's system, a finger on its screen and a made-up server: all of this, a second finger, the app lock coming up while you hold a song, the order after a restart, every page upright, on its side and in large text, and 100 starts in a row. On a Fairphone 6, with the pointer: the update from 1.0.21 with a PIN, a song's menu by holding, playing, moving a song in "Up next", lock and unlock. Not tried: a real Navidrome, a real finger on the phone, and turning the phone itself.

## v1.0.21 (2026-12-28)

**Fixed: the player fits when the phone is on its side, and its buttons are whole in large text.** Sideways the big play buttons were cut off at the bottom, and in very large text "Play" and "Shuffle" could be broken inside a word; now they stand below each other when there is no room. Long lines and the answers of a question are whole too. The app lock's PIN is kept more carefully: when the phone's storage is full or its keyring doesn't take a new PIN, NaviCtrl says so and your old PIN keeps working, and your PIN and sign-in stay when the phone's keyring service, gnome-keyring, is replaced by its successor oo7. A rare case in which the app wouldn't have opened is gone; it was found in another Ctrl app and never seen in NaviCtrl. Tested on a PC with the phone's system and a made-up server: all of this, a full storage, "Forgot PIN?" and 100 starts in a row. On a Fairphone 6: the update from 1.0.20 with a PIN. Not tried: a real Navidrome, a real finger, and turning the phone itself.

## v1.0.20 (2026-12-27)

**Fixed:** When the saved sign-in can't be read any more, or this phone's keyring doesn't answer, the sign-in page now says so, and for the keyring it has a "Try again" button; before, it came without a reason. Saving your settings to a file that exists already no longer leaves a cut-off file when the phone's storage is full (found by reading the code). When the app lock comes on while your PIN is being checked or while "Turn off app lock" is still at work, the lock now stays on and the PIN is asked again; before, the lock could go off anyway (found by reading the code). Unlocking with your fingerprint: the app asks for your finger on every lock while it is in front, stops asking when you leave it, and tries once more when another program has the reader. When you leave Settings while it asks for your finger to turn this on, it stays off. Before, the reader could stay busy after you left, so that nothing else could use it. A setting you change now counts everywhere in the app at once. A cover that was only half saved is no longer shown like that for weeks (found by reading the code). When the app locks while you are changing your PIN and a finger opens it again, the current PIN is asked first once more; before, a new PIN could be set without it. The account button and the delete key of the PIN page have names for screen readers. Short messages at the bottom are no longer broken inside a word, and long ones stay inside their frame. The mark of the song that is playing no longer lies over its title. With very large text, pages are no longer wider than the screen: long words, buttons and rows go on a second line. Checked with a stand-in server on a Fairphone 6 and on a PC with the phone's system; the fingerprint only with a stand-in reader, not with a real finger.

## v1.0.19 (2026-12-26)

**Fixed:** A link or a call from another app now waits for your PIN while NaviCtrl is locked: nothing opens and no music starts before that, and only the last one counts. No call from outside can bring up the page that sets or changes the PIN. NaviCtrl now says so when a setting can't be saved, for example because the phone's storage is full. Turning on fingerprint unlock asks for your PIN first, and the page that asks for the PIN in Settings has a back button. Tried on the phone with a made-up music server and without sound: opening pages and playing songs from outside while locked, a setting that couldn't be saved, and the update from 1.0.18 with a PIN. The fingerprint part was tried with a stand-in reader, not with a real finger.

## v1.0.18 (2026-12-25)

With a proxy set on the phone (http_proxy), songs didn't play: the app hands them to the player from an address of its own on the phone, and that was sent to the proxy too. Seen on a phone with 1.0.17 with a proxy that didn't answer; this version played with the same setting. Only the app's own address goes past the proxy, everything else still uses it.

Several jumps in a song shortly after each other now wait for one another, so the player gets one at a time. Tried on a phone: three quick jumps ended at the right place and the song played on, and one song went into the next by itself.

## v1.0.17 (2026-12-25)

**Fixed:** a sound service that doesn't answer no longer freezes the app. The player is told what to do, and asked where it is, on threads of its own.
**Fixed:** without a connection the whole queue ran past in seconds. Now playing stops after three songs in a row that can't be loaded, and stands at the first of them.
**Fixed:** the PIN keys no longer move when the text above them changes or goes.
**New:** a short vibration for PIN keys, switches and another tab, and a firmer one for a wrong PIN. It follows the phone's own feedback setting and makes no sound.
Seen on a Fairphone 6 with a made-up server: streaming, jumping in a song, the next song without a gap, no connection, a sound service that never answers, and an update from 1.0.16 with a PIN and damaged files. Not tried: a real Navidrome server, listening to the sound, pausing while streaming, and feeling the vibrations.

## v1.0.16 (2026-12-25)

**Fixed:** When a file of NaviCtrl can't be read (settings, servers, downloads, the play queue, the app lock's own file), a copy of it is kept first, NaviCtrl goes on with what could be read and says so once, and the app lock stays on. The lists of downloads and of the play queue are no longer saved unencrypted when the phone's keyring doesn't answer: they are saved later, encrypted. Signing out only counts when it is really saved on the phone; if that isn't possible, NaviCtrl says so. While choosing or entering the app PIN, the keys stay in place when the text above them changes. When a server sends a change on to another address, NaviCtrl no longer takes that for done. Seen on a Fairphone 6 with a made-up server: the update with an app PIN set, damaged settings and lock files, a keyring that doesn't answer, signing out refused while nothing could be saved, turning the app lock on and off with a restart after each, and a downloaded song that starts. Changes sent on to another address were only tried in automatic tests. Not tried: sound, streaming from a server, a real Navidrome server and fingerprint unlock.

## v1.0.15 (2026-12-24)

**Fixed:** Turning off the app lock while your phone's keyring doesn't answer now leaves the lock on and says so. Before, NaviCtrl could come back locked with no PIN that opened it, and you had to sign in again. A keyring that doesn't answer no longer counts as a wrong PIN either. After wrong PINs, a wait that is over no longer starts again when you open NaviCtrl again. Source code and Report a bug now open this app's own page.

## v1.0.14 (2026-12-24)

Pull down to refresh now also works on a list that is shorter than the screen, such as a few playlists. While NaviCtrl is locked, its PIN page no longer wakes the phone twice a second.

## v1.0.13 (2026-12-23)

"Forgot PIN?" now says exactly what it deletes (every account, the downloads, played music and artwork kept on this phone), asks twice, and takes the app lock off only after everything is deleted, also when the app is stopped halfway. Texts that were cut off at large text in German, French and Dutch now fit, and the player no longer shows "Playing from" when nothing plays.

## v1.0.12 (2026-12-22)

**New:** internet radio. The stations on your server's list are under Playlists › Radio; your phone plays them directly, shows the song the station names, and never sends the station your sign-in.

## v1.0.11 (2026-12-22)

**New:** Star ratings: rate a song from one to five stars in its menu, in any list and in Now playing. Rated songs show their stars in the lists, and the ratings are kept on your server.

## v1.0.10 (2026-12-22)

Messages at the bottom now show above the tab bar and above the mini player instead of covering them, and wrap instead of being cut off. Tapping the tab you are already on scrolls its list back to the top.

## v1.0.9 (2026-12-16)

The app lock is harder to get around: the lock stays on when its settings file is removed, the wait after wrong PINs survives a restart, and Forgot PIN asks for the phone's password first. A new server over plain HTTP is only accepted on a home or private address. Online lyrics are off until you switch them on (existing settings are kept).

## v1.0.8 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.7 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.6 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.5 (2026-12-14)

Screens line up with the Android app: content and top bars 20 px from both edges, no doubled top bar padding.

## v1.0.4 (2026-12-14)

The Ctrl Tonal look of the Android app: colours from one tone (colour from the system accent by default), floating tab bar, new cards and top bars, mini player in the bar tone, new app icon, system fonts.

## v1.0.3 (2026-12-14)

The equalizer icon is now bundled.

## v1.0.2 (2026-12-13)

The app could make two encryption keys at once and lose data sealed with the first; background checks could hang the first time they needed the keyring.

## v1.0.1 (2026-12-13)

Background checks could hang the first time they needed the keyring.

## v1.0.0 (2026-12-13)

First release.
