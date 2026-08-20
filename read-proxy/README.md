# proxy-m365

Credential-isolating, read-only Microsoft Graph reverse proxy for a two-VM OpenShell deployment.

Gateway A holds only a static inter-VM capability bearer. The loopback forwarder preserves the
CLI's standard `Authorization: Bearer ...` header across the VM boundary. The integration
forwarder translates it to `X-M365-Read-Bearer` before entering OpenShell's exposed-service
virtual host, where `Authorization` is reserved. The proxy accepts either form, validates the
capability, fences the Graph method and path, and sends a second OpenShell credential placeholder
toward `graph.microsoft.com`. Gateway B owns the Entra refresh token and resolves that placeholder
at egress.

```text
OpenClaw + m365 CLI -> agent-forwarder -> integration-forwarder
  -> OpenShell proxy sandbox -> OpenShell credential substitution -> Microsoft Graph
```

This first milestone permits delegated `/me` reads for messages, mail folders, events, calendars,
and calendar groups. It rejects writes, `/users/...`, attachments, and unrelated Graph APIs.

`deploy/systemd` contains the durable host-side processes for the agent forwarder, proxy process,
integration forwarder, OpenClaw gateway, and dashboard port forward. The agent sandbox must attach
an inter-VM provider whose governed endpoint is the integration VM Service; the proxy sandbox must
attach the `microsoft365` provider that owns the OAuth refresh token.

The upstream CLI repository owns the generic OpenClaw skill at
`skills/microsoft365/SKILL.md`. `agent-image/SKILL.md` is the deployment overlay: it uses the
loopback launcher required by OpenClaw managed-proxy mode and the two-VM read-only route.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
docker build -t localhost/m365/proxy-m365:v1 -f Containerfile .
```

Runtime variables are `INTER_VM_BEARER_SHA256`, `CLIMICROSOFT365_ACCESS_TOKEN`, optional
`LISTEN_ADDR` (default `127.0.0.1:18080`), and optional `GRAPH_API_BASE` for tests. Never pass a
real Graph token as `CLIMICROSOFT365_ACCESS_TOKEN`; OpenShell must supply its placeholder.

The example provider file contains `TENANT_ID` and must be rendered with the deployment tenant
before registration. OAuth refresh material and inter-VM bearer values must never be committed.

`agent-image/Containerfile` layers the pinned CLI package, loopback forwarder, and OpenClaw skill
onto the standard OpenClaw sandbox image. Build `agent-image/cli.tgz` from CLI commit `3e2ee87`
with `npm pack` before building the agent image; the generated package is intentionally ignored.
