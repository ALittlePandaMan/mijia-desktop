#!/bin/sh
set -eu

test "$(id -u)" = 0
cd "$(dirname "$0")"
site=/srv/mijia-website
test -d "$site/releases"
test -L "$site/current"
test -f "$site/current/index.html"
if ! id mijia-site-sync >/dev/null 2>&1; then
    useradd --system --user-group --no-create-home --shell /usr/sbin/nologin mijia-site-sync
fi
chgrp mijia-site-sync "$site" "$site/releases"
chmod g+w "$site" "$site/releases"
install -d -m 0755 /usr/local/lib/mijia-website-sync
install -m 0644 sync.py /usr/local/lib/mijia-website-sync/sync.py
install -m 0644 mijia-website-sync.service mijia-website-sync.timer /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now mijia-website-sync.timer
