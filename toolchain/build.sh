#!/bin/bash
# Builds Rattle's compiler from source, as its bootstrap.sh does, but in parts, since a job on
# GitHub ends after 6 hours. .github/workflows/rattle-toolchain.yml runs them.
#
#   build.sh fetch DIR            gets Rattle's source, at the commit in rattle.lock
#   build.sh stage1 DIR MINUTES   stages 0 and 1; if the time runs out, the next run goes on
#   build.sh finish DIR           stages 2 to 5, from DIR/rattle/build/stage1
#   build.sh pack DIR OUT         packs the compiler and its notices in OUT, and checks its hash
#   build.sh candidate-archive DIR OUT   package for comparison only, without claiming a match
set -euo pipefail

here=$(dirname "$(realpath "$0")")
commit=$(sed -n 's/^commit=//p' "$here/rattle.lock")
sha256=$(sed -n 's/^sha256=//p' "$here/rattle.lock")

usage() {
  sed -n '5,9s/^# *//p' "$0" >&2
  exit 2
}

# Rattle's steps are functions that run from its folder.
enter() {
  cd "$1/rattle"
  source bootstrap/steps.sh
  mkdir -p build/stage{1..5}
  export ANTT_CACHE_DIR=$PWD/build/stage1/antt-cache
  echo "Stage 0"
  (cd ../antt && rustup target add x86_64-unknown-linux-musl)
  build_antt
  generate_sources
  bootstrap/mounts/generate.sh
}

fetch() {
  git init --quiet "$1"
  git -C "$1" fetch --quiet --depth 1 https://github.com/anthropics/rattle "$commit"
  git -C "$1" checkout --quiet --detach "$commit"
}

stage1() {
  if [ -x "$1/rattle/build/stage1/bootstrap" ]; then
    echo "Stage 1 is done already."
    return
  fi
  enter "$1"
  echo "Stage 1, for up to $2 minutes"
  local status=0
  timeout --kill-after=60 "$2m" bash -c '
    set -euo pipefail
    source bootstrap/steps.sh
    compile_with_antt build/stage1/bootstrap' || status=$?
  case $status in
    0) echo "Stage 1 is done." ;;
    124 | 137) echo "Out of time. The next run goes on from here." ;;
    *) exit "$status" ;;
  esac
}

finish() {
  local stage
  [ -x "$1/rattle/build/stage1/bootstrap" ] || { echo "error: stage 1 isn't done" >&2; exit 1; }
  enter "$1"
  # As in bootstrap.sh.
  echo "Stage 2"
  compile_with_prover build/stage1/bootstrap build/stage2
  build_image
  link build/stage1/bootstrap build/stage2 rattle --image "$image"
  echo "Stage 3"
  optimize build/stage2/rattle build/stage3
  link build/stage2/rattle build/stage3 rattle --image "$image"
  for stage in 4 5; do
    echo "Stage $stage"
    optimize "build/stage$((stage - 1))/rattle" "build/stage$stage" -O3 --profile compiler/cli/rattle/profile.txt
    link "build/stage$((stage - 1))/rattle" "build/stage$stage" rattle --image "$image"
  done
  diff --recursive --brief build/stage4 build/stage5
  echo "Stages 4 and 5 are equal."
  echo "compiler: $(sha256sum build/stage5/rattle | cut -d ' ' -f 1)"
}

pack() {
  local out name got
  mkdir -p "$2"
  out=$(realpath "$2")
  cd "$1/rattle"

  # Rattle's script asks crates.io for each crate, which fails for one that was yanked since
  # (serde_core 1.0.229). So this looks first among those that the build has downloaded.
  # shellcheck disable=SC2016
  sed 's#^  manifest=$(cargo metadata#  manifest=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$1-$2"/Cargo.toml 2> /dev/null | head -n 1 || true)\n  [ "$manifest" ] || manifest=$(cargo metadata#' \
    bootstrap/notices.sh > build/notices.sh
  bash build/notices.sh

  name=rattle-${commit:0:12}-x86_64-linux
  rm -rf "build/$name"
  mkdir "build/$name"
  install build/stage5/rattle "build/$name/rattle"
  cp -r build/notices "build/$name/notices"
  echo "Built from https://github.com/anthropics/rattle/tree/$commit" > "build/$name/SOURCE"
  tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -cf - -C build "$name" |
    xz -T0 -6 > "$out/$name.tar.xz"
  (cd "$out" && sha256sum "$name.tar.xz" > "$name.tar.xz.sha256" && cat "$name.tar.xz.sha256")

  got=$(sha256sum build/stage5/rattle | cut -d ' ' -f 1)
  echo "compiler: $got"
  if [ "${3:-}" = candidate ]; then
    echo "Experimental build only. Compare with an independent build before use."
    return
  fi
  if [ "$got" != "$sha256" ]; then
    echo "error: rattle.lock expects $sha256" >&2
    exit 1
  fi
  echo "It is the compiler that rattle.lock expects."
}

case "${1:-}-$#" in
  fetch-2 | stage1-3 | finish-2 | pack-3) "$@" ;;
  candidate-archive-3) pack "$2" "$3" candidate ;;
  *) usage ;;
esac
