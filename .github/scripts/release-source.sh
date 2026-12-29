#!/usr/bin/env bash
# Resolve the ref before any job gets a signing secret. Full history and tags come from checkout.
set -euo pipefail

fail() { echo "::error::$1" >&2; exit 1; }

sha=$GITHUB_SHA
tag_object=
if [[ -n $RELEASE_TAG || -n $RELEASE_SHA ]]; then
  [[ $GITHUB_EVENT_NAME == workflow_dispatch && $GITHUB_REF == refs/heads/main ]] ||
    fail "Production releases must run on main."
  [[ $RELEASE_TAG =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] ||
    fail "A release needs a version tag."
  [[ $RELEASE_SHA =~ ^[0-9a-f]{40}$ ]] || fail "A release needs the SHA from the tag push."
  tag_object=$(git rev-parse --verify "refs/tags/$RELEASE_TAG") || fail "Release tag not found."
  sha=$(git rev-parse --verify "refs/tags/$RELEASE_TAG^{commit}") || fail "Tag has no commit."
  [[ $RELEASE_SHA == "$tag_object" || $RELEASE_SHA == "$sha" ]] ||
    fail "The pushed SHA does not match the release tag."
  git merge-base --is-ancestor "$sha" "$GITHUB_SHA" ||
    fail "The tagged revision is not on main."
fi
{
  echo "tag=$RELEASE_TAG"
  echo "sha=$sha"
  echo "tag_object=$tag_object"
} >> "$GITHUB_OUTPUT"
