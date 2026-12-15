#!/bin/sh
# Builds the phone release tarball: NaviCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (navictrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/NaviCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/navictrl "$R/"
cp data/com.vknxworks.NaviCtrl.desktop data/com.vknxworks.NaviCtrl.metainfo.xml data/icons/com.vknxworks.NaviCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs NaviCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs: gtk4.0 libadwaita gnome-keyring (gst-plugins-base, gst-plugins-good and gst-libav for playback)
#   sudo apk add gtk4.0 libadwaita gnome-keyring gst-plugins-base gst-plugins-good gst-libav
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 navictrl ~/.local/bin/
sed "s#^Exec=navictrl#Exec=$HOME/.local/bin/navictrl#" com.vknxworks.NaviCtrl.desktop > ~/.local/share/applications/com.vknxworks.NaviCtrl.desktop
install -m 644 com.vknxworks.NaviCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
pkill -x navictrl 2>/dev/null || true
echo "NaviCtrl installed. Open it from the app grid."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
