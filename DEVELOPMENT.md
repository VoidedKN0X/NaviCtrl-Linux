# Developing NaviCtrl for Linux

## Build

```sh
scripts/make-sysroot.sh                            # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                   # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh    # build and install into the phone's ~/.local
scripts/make-release.sh                            # the release tarball
cargo run                                          # run on this computer for testing
cargo test                                         # unit tests (cargo test -- --ignored asks LRCLIB live)
python3 -I scripts/i18n.py table . <NaviCtrl Android>/app/src/main/res   # translation tables
```

`NAVICTRL_TEST=1` runs a separate test instance (its own app ID and keyring items; point
`XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` at a temporary folder too).

For checking screens on a device: `NAVICTRL_TAB=search`, `NAVICTRL_PAGE=you` (or `settings`,
`equalizer`, `downloads`, `shares`, `accounts`, `album/<id>`, `artist/<id>`, `playlist/<id>`,
`now-playing`, `panel/lyrics`, `shuffle-all`, `play-album/<id>`, …, several separated by commas),
`NAVICTRL_THEME=light`, `NAVICTRL_SEARCH=<text>`, `NAVICTRL_MUSIC_DIR=<folder>` (music on this
phone from another folder) and `NAVICTRL_SIGNIN='<address>|<user>|<password>'` or `local` (signs
in when there's no account yet). `NAVICTRL_TEST_FRAMES=12` (test instances) scrolls the visible tab for 4 s after
12 s and prints the frame times (`CTRL_BLUR=0` turns the tab bar's blur off, `CTRL_BLUR_RADIUS=<dp>` sets its radius).


## Test builds

Every test and measuring hook above (`*_TEST`, `*_TAB`, `*_PAGE`, `*_TEST_FRAMES`, `CTRL_BLUR*`, sign-in
and sample hooks) exists only in builds with the `testhooks` cargo feature, which is off by default and
never used by `scripts/make-release.sh` or `scripts/install-phone.sh`:
`scripts/build-phone.sh --features testhooks`. Logging is quiet by default (warnings and errors only);
`RUST_LOG=navictrl=debug` shows more.
