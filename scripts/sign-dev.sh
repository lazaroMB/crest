#!/usr/bin/env bash
# Signs a development build of crest on macOS with an identity of your
# keychain, so the Keychain treats every rebuild as the same program.
#
#   CREST_CODESIGN_IDENTITY="Developer ID Application: ..." \
#       scripts/sign-dev.sh <crest binary | crest.app>
#
# The Keychain remembers which program may read an entry by its code
# signature. An unsigned binary is a new program after each rebuild, so
# macOS asks for the login password again for every secret crest reads.
# Signed with one identity and the identifier of crest.app
# (mx.twocrest.crest), every build is the same program to it; with the
# Developer ID of the releases it is also the same program as the
# installed crest.app.
#
# No notarization and no hardened runtime: this is for running your own
# build, not for distributing it (scripts/sign-macos.sh does that).
# `security find-identity -v -p codesigning` lists the identities.
#
# Compatible with Bash 3.2 (macOS).

set -euo pipefail

IDENTIFIER=mx.twocrest.crest

die() {
    echo "sign-dev.sh: $*" >&2
    exit 1
}

[ $# -eq 1 ] || die "usage: scripts/sign-dev.sh <crest binary | crest.app>"
[ -e "$1" ] || die "$1 does not exist"
[ -n "${CREST_CODESIGN_IDENTITY:-}" ] || die "CREST_CODESIGN_IDENTITY is not set"
command -v codesign >/dev/null 2>&1 || die "codesign not found (macOS only)"

codesign --force --sign "$CREST_CODESIGN_IDENTITY" --identifier "$IDENTIFIER" "$1"
echo "sign-dev.sh: signed $1 as $IDENTIFIER"
