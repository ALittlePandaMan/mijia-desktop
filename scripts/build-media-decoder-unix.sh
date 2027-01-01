#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
host_os="$(uname -s)"
if [[ -z "${MIJIA_MEDIA_OS:-}" ]]; then
 case "$host_os" in
  Linux) MIJIA_MEDIA_OS=linux ;;
  Darwin) MIJIA_MEDIA_OS=macos ;;
  *) echo "Unsupported host OS: $host_os" >&2; exit 1 ;;
 esac
fi
if [[ -z "${MIJIA_MEDIA_ARCH:-}" ]]; then
 case "$(uname -m)" in
  x86_64|amd64) MIJIA_MEDIA_ARCH=x64 ;;
  arm64|aarch64) MIJIA_MEDIA_ARCH=arm64 ;;
  *) echo "Unsupported host architecture: $(uname -m)" >&2; exit 1 ;;
 esac
fi
export MIJIA_MEDIA_OS MIJIA_MEDIA_ARCH
work="${MIJIA_MEDIA_WORK:-$root/.tools/media-build-$MIJIA_MEDIA_OS-$MIJIA_MEDIA_ARCH}"
dest="${MIJIA_MEDIA_DEST:-$root/src-tauri/media-decoder}"
mkdir -p "$work"
rm -rf "$dest"
mkdir -p "$dest"

verify_sha256() {
 node --input-type=module - "$1" "$2" <<'NODE'
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';

const [, , expected, file] = process.argv;
const digest = createHash('sha256');
for await (const chunk of createReadStream(file)) digest.update(chunk);
if (digest.digest('hex') !== expected) {
  console.error('FFmpeg source SHA-256 mismatch');
  process.exit(1);
}
NODE
}

archive="$work/ffmpeg-source.tar.xz"
IFS=$'\t' read -r version url sha < <(node -e 'const p=require("./native/media-decoder.json");console.log([p.version,p.sourceUrl,p.sourceSha256].join("\t"))')
if [[ ! -f "$archive" ]]; then
 echo "Fetching pinned FFmpeg $version source"
 curl --fail --silent --show-error --location --connect-timeout 15 --max-time 180 --retry 2 -o "$archive.partial" "$url"
 verify_sha256 "$sha" "$archive.partial"
 mv "$archive.partial" "$archive"
fi
verify_sha256 "$sha" "$archive"

build=$(mktemp -d "$work/build.XXXXXX")
trap 'rm -rf "$build"' EXIT
tar -xJf "$archive" -C "$build"
export MIJIA_MEDIA_SOURCE="$build/ffmpeg-$version"
export MIJIA_MEDIA_OUTPUT="$build/installed"
bash native/build-decoder.sh
prefix="$MIJIA_MEDIA_OUTPUT"

if [[ "$MIJIA_MEDIA_OS" == linux ]]; then
 libs=(libavcodec.so.63 libavformat.so.63 libavutil.so.61 libswscale.so.10 libswresample.so.7)
 gcc -O2 -std=c11 -I "$prefix/include" native/media-decoder.c \
  -L "$prefix/lib" -lavformat -lavcodec -lswscale -lswresample -lavutil -lm \
  -Wl,-rpath,'$ORIGIN' -o "$dest/mijia-media-decoder"
 for lib in "${libs[@]}"; do
  cp -L "$prefix/lib/$lib" "$dest/$lib"
  chmod 0644 "$dest/$lib"
 done
 chmod 0755 "$dest/mijia-media-decoder"
 for binary in "$dest/mijia-media-decoder" "$dest"/lib*.so.*; do
  patchelf --force-rpath --set-rpath '$ORIGIN' "$binary"
  needed="$(readelf -d "$binary" | awk -F'[][]' '/\(NEEDED\)/{print $2}')"
  while IFS= read -r dep; do
   [[ -z "$dep" ]] && continue
   if [[ ! "$dep" =~ ^(libavcodec\.so\.63|libavformat\.so\.63|libavutil\.so\.61|libswscale\.so\.10|libswresample\.so\.7|libc\.so\.6|libm\.so\.6|libpthread\.so\.0|libdl\.so\.2|libgcc_s\.so\.1|ld-linux.*\.so\.[0-9]+)$ ]]; then
    echo "Unexpected shared library dependency in $binary: $dep" >&2
    exit 1
   fi
  done <<<"$needed"
  highest="$(objdump -T "$binary" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sort -Vu | tail -n 1 || true)"
  if [[ -n "$highest" && "$(printf 'GLIBC_2.35\n%s\n' "$highest" | sort -Vu | tail -n 1)" != "GLIBC_2.35" ]]; then
   echo "Decoder binary $binary requires $highest, exceeding the GLIBC_2.35 baseline" >&2
   exit 1
  fi
 done
elif [[ "$MIJIA_MEDIA_OS" == macos ]]; then
 libs=(libavcodec.63.dylib libavformat.63.dylib libavutil.61.dylib libswscale.10.dylib libswresample.7.dylib)
 clang -O2 -std=c11 -mmacosx-version-min=12.0 -I "$prefix/include" native/media-decoder.c \
  -L "$prefix/lib" -lavformat -lavcodec -lswscale -lswresample -lavutil -lm \
  -Wl,-rpath,@loader_path -o "$dest/mijia-media-decoder"
 for lib in "${libs[@]}"; do
  cp -L "$prefix/lib/$lib" "$dest/$lib"
  chmod 0644 "$dest/$lib"
 done
 chmod 0755 "$dest/mijia-media-decoder"
 relocate_macos_binary() {
  local target="$1"
  while IFS= read -r ref; do
   [[ -z "$ref" ]] && continue
   local base="${ref##*/}"
   for dep in "${libs[@]}"; do
    local stem="${dep%%.*}"
    if [[ "$base" == "$dep" || "$base" == "$stem".*.dylib ]]; then
     install_name_tool -change "$ref" "@loader_path/$dep" "$target"
     break
    fi
   done
  done < <(otool -L "$target" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/Library/|@loader_path/)' || true)
 }
 for lib in "${libs[@]}"; do
  install_name_tool -id "@loader_path/$lib" "$dest/$lib"
  relocate_macos_binary "$dest/$lib"
 done
 relocate_macos_binary "$dest/mijia-media-decoder"
 for binary in "$dest"/lib*.dylib "$dest/mijia-media-decoder"; do
  if otool -L "$binary" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/Library/|@loader_path/)'; then
   echo "Unexpected non-relocated dylib reference in $binary" >&2
   exit 1
  fi
  codesign --force --sign - "$binary"
  codesign --verify --strict "$binary"
 done
else
 echo "Unsupported Unix decoder OS: $MIJIA_MEDIA_OS" >&2
 exit 1
fi

cp "$MIJIA_MEDIA_SOURCE/COPYING.LGPLv2.1" "$archive" native/build-decoder.sh native/media-decoder.json "$dest/"
node scripts/write-media-decoder-manifest.mjs "$dest"
set +e
"$dest/mijia-media-decoder"
code=$?
set -e
if [[ "$code" -ne 2 ]]; then
 echo "Built Unix decoder did not reject empty launch with code 2 (got $code)" >&2
 exit 1
fi
