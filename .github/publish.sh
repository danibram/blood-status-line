#!/usr/bin/env bash
set -euo pipefail

tag=${1:?Expected a release tag}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
version=${tag#v}
cd dist
files=()
for platform in linux-arm64 linux-x86_64 macos-arm64; do
  file="blood-status-line-$version-$platform.tar.gz"
  tar -tzf "$file" blood-status-line LICENSE licenses/blood/LICENSE >/dev/null
  files+=("$file")
done
sha256sum "${files[@]}" > SHA256SUMS
files+=(SHA256SUMS)

if gh release view "$tag" >/dev/null 2>&1; then
  existing=$(mktemp -d)
  trap 'rm -rf "$existing"' EXIT
  gh release view "$tag" --json assets --jq '.assets[].name' > "$existing/names"
  missing=()
  for file in "${files[@]}"; do
    if grep -Fxq "$file" "$existing/names"; then
      gh release download "$tag" -p "$file" -D "$existing"
      cmp "$file" "$existing/$file"
    else
      missing+=("$file")
    fi
  done
  if (( ${#missing[@]} )); then
    gh release upload "$tag" "${missing[@]}"
  fi
else
  gh release create "$tag" --verify-tag --title "Blood Status Line $tag" \
    --notes "Download the archive for your platform and verify it against SHA256SUMS. [Setup instructions](https://github.com/$GITHUB_REPOSITORY/blob/$tag/README.md)." \
    "${files[@]}"
fi
