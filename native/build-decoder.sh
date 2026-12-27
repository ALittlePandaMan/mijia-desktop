#!/usr/bin/env bash
set -euo pipefail
: "${MIJIA_MEDIA_SOURCE:?}" "${MIJIA_MEDIA_OUTPUT:?}"
os="${MIJIA_MEDIA_OS:-windows}"
arch=x86_64
if [[ "${MIJIA_MEDIA_ARCH:-x64}" == arm64 ]]; then
 arch=aarch64
fi
cflags=(-O2)
link=()
case "$os" in
 windows)
  target_os=mingw32
  if [[ "$arch" == aarch64 ]]; then
   tools=(--enable-cross-compile --cross-prefix=aarch64-w64-mingw32- \
    --cc=aarch64-w64-mingw32-clang --ld=aarch64-w64-mingw32-clang \
    --ar=llvm-ar --nm=llvm-nm --ranlib=llvm-ranlib --strip=llvm-strip \
    --windres=aarch64-w64-mingw32-windres)
   build=(make)
  elif [[ "${MIJIA_MEDIA_CROSS:-}" == 1 ]]; then
   link=(--extra-ldflags=-static-libgcc)
   tools=(--enable-cross-compile --cross-prefix=x86_64-w64-mingw32- --cc=x86_64-w64-mingw32-gcc-win32 --ld=x86_64-w64-mingw32-gcc-win32)
   build=(make)
  else
   : "${MIJIA_MEDIA_TOOLCHAIN:?}" "${MIJIA_MEDIA_NASM:?}"
   export PATH="$(cygpath -u "$MIJIA_MEDIA_TOOLCHAIN"):$(cygpath -u "$MIJIA_MEDIA_NASM"):$PATH"
   link=(--extra-ldflags=-static-libgcc)
   tools=(--cc=gcc --cxx=g++ --ld=gcc)
   build=(mingw32-make.exe "SHELL=$(cygpath -m /usr/bin/sh.exe)")
  fi ;;
 linux)
  target_os=linux
  tools=(--cc=gcc --ld=gcc)
  if [[ "$arch" == x86_64 ]] && ! command -v nasm >/dev/null 2>&1 && ! command -v yasm >/dev/null 2>&1; then
   tools+=(--disable-x86asm)
  fi
  build=(make) ;;
 macos)
  target_os=darwin
  cflags=(-O2 -mmacosx-version-min=12.0)
  link=(--extra-ldflags=-mmacosx-version-min=12.0)
  tools=(--cc=clang --ld=clang)
  if [[ "$arch" == x86_64 ]] && ! command -v nasm >/dev/null 2>&1 && ! command -v yasm >/dev/null 2>&1; then
   tools+=(--disable-x86asm)
  fi
  build=(make) ;;
 *) echo "Unsupported decoder OS: $os" >&2; exit 1 ;;
esac
cd "$MIJIA_MEDIA_SOURCE"
./configure --target-os="$target_os" --arch="$arch" "${tools[@]}" \
 --disable-autodetect --disable-everything --enable-shared --disable-static \
 --disable-programs --disable-doc --disable-debug --enable-small --disable-network --disable-avdevice --disable-avfilter \
 --enable-avcodec --enable-avformat --enable-avutil --enable-swscale --enable-swresample \
 --enable-decoder=h264,hevc,aac,opus,pcm_s16le,pcm_alaw,pcm_mulaw \
 --enable-parser=h264,hevc,aac,opus --enable-demuxer=mpegts,mov \
 --extra-cflags="${cflags[*]}" "${link[@]}" --prefix="$MIJIA_MEDIA_OUTPUT"
"${build[@]}" -j4
"${build[@]}" install
