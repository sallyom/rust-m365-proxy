#!/bin/sh
set -eu

# OpenClaw managed-proxy mode clears NO_PROXY for tool children. Restore
# bypass for the M365 loopback forwarder only; external traffic stays governed.
loopback_no_proxy='127.0.0.1,localhost,::1'
NO_PROXY="$loopback_no_proxy${NO_PROXY:+,$NO_PROXY}"
no_proxy="$loopback_no_proxy${no_proxy:+,$no_proxy}"
export NO_PROXY no_proxy

exec /usr/local/bin/m365 "$@"
