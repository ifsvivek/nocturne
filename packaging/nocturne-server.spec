# RPM of the headless server for Fedora, built in a fedora container by scripts/package-rpm.sh server (Source0 is the tree tarball it makes). The binary is prebuilt on debian:stable by scripts/build-linux-bin.sh and passed as %{srvpath}. Released apart from the app (nocturne.spec), with its own version.
# Linked libraries (glibc, libgcc_s, libdbus-1) are found by rpm's automatic requirements; nothing is dlopen()ed.
%global debug_package %{nil}
%global __os_install_post %{nil}

Name:           nocturne-server
Version:        %{?pkgver}%{!?pkgver:1.0.0}
Release:        1%{?dist}
Summary:        NOCTURNE headless media server
License:        GPL-3.0-or-later
URL:            https://nocturne.ifsvivek.in
Source0:        %{name}-%{version}.tar.gz

Recommends:     gnome-keyring
Suggests:       cloudflared
Suggests:       gvfs-smb
Suggests:       nfs-utils
# Thumbnails cut from videos, stream details and subtitle conversion of local files, never playback (ffmpeg or Fedora's ffmpeg-free).
Suggests:       /usr/bin/ffmpeg
# The web client the official Jellyfin phone apps load from the gateway when no Jellyfin server is a source.
Suggests:       jellyfin-web

%description
Library manager, downloads, requests, gateway and storage modules behind one
REST and WebSocket API, with a web dashboard. Used by the NOCTURNE desktop
app; runs alone on a headless machine.

%prep
%autosetup

%install
install -Dm755 %{srvpath} %{buildroot}%{_bindir}/nocturne-server
install -Dm644 LICENSE THIRD_PARTY_NOTICES.md -t %{buildroot}%{_datadir}/licenses/%{name}

%files
%license %{_datadir}/licenses/%{name}/LICENSE
%{_datadir}/licenses/%{name}/THIRD_PARTY_NOTICES.md
%{_bindir}/nocturne-server
