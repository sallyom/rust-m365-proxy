# proxy-m365-write

Governed Microsoft 365 write path for a two-VM OpenShell/OpenClaw deployment. It can create an Outlook draft and, under a separate approval, send that exact tool-created draft. It cannot update or delete an item, add attachments, use `/sendMail`, or access another Graph write endpoint.

## Approval flow

OpenClaw first runs `m365-draft propose`. That command saves a local proposal and prints its complete contents, ID, and SHA-256 digest; it makes no network request. After the user explicitly confirms that exact ID in a later message, OpenClaw may run `m365-draft approve --id ...`. The tool verifies the digest and invokes the loopback write path once.

Draft approval never implies send approval. After draft creation, `m365-draft propose-send --draft-proposal-id ...` creates a second local proposal bound to the source proposal, Graph draft ID, and original content digest. Only a later confirmation of that exact send proposal allows `m365-draft approve-send --id ...`. Both proposal types become non-replayable after execution.

```text
OpenClaw
  │ propose (local file only)
  └─ user confirms exact proposal ID
       │
       ▼
m365-draft approve ── bearer placeholder ──► agent forwarder (agent VM)
       ── OpenShell substitutes inter-VM capability ──► integration forwarder
       ──► draft-only Rust proxy (integration VM sandbox)
       ── Graph token placeholder ──► OpenShell substitutes OAuth token
       ──► POST graph.microsoft.com/v1.0/me/messages

m365-draft propose-send (local only) ──► separate user confirmation
       ──► m365-draft approve-send
       ──► POST graph.microsoft.com/v1.0/me/messages/{draft-id}/send
```

The real Graph access and refresh tokens live only in the integration VM's OpenShell provider. The agent VM has only a separate, static inter-VM capability. Breaking out of the OpenClaw sandbox therefore does not reveal the Microsoft credential. Defense is layered: both forwarders require the exact method/path, the Rust proxy authenticates the inter-VM capability and validates/re-serializes a strict draft schema, and the integration OpenShell policy permits only the proxy binary to contact Graph.

The approval separation in `agent-tool/SKILL.md` is an agent workflow control. Independently, the proxy permits only create-draft and send-identified-draft shapes; send bodies must be empty. A future milestone can make approval itself cryptographically or externally enforced rather than relying on the skill/tool boundary.

## OpenShell compatibility notes

With OpenShell `0.0.105+rhaiv.0`, create provider credentials using their injectable environment-variable keys (`M365_WRITE_INTERVM_BEARER` and `CLIMICROSOFT365_ACCESS_TOKEN`). Configure OAuth refresh metadata separately with `openshell provider refresh configure`.

The deployed RHAI supervisor rejects custom static keys as unclassified. Match the working two-VM setup by setting the integration gateway's `supervisor_image` to `quay.io/opendatahub/odh-openshell-supervisor:v0.0.99-rhaiv.0` before creating the proxy sandbox. Also declare TCP port `18791` on the integration VM's KubeVirt masquerade interface; creating a Service alone does not expose an undeclared guest port.

Provider values attached after the agent sandbox was created are delivered dynamically, but SSH-based `sandbox exec` processes do not inherit them. The deployed tool therefore reads an opaque `openshell:resolve:env:v1..._M365_WRITE_INTERVM_BEARER` marker from `/sandbox/.m365-write/intervm-placeholder` when the environment marker is absent. This marker is not the capability secret; the agent VM gateway resolves it only for the attached provider.

## Local run without a Microsoft tenant

`examples/mock_graph_server.rs` is a standalone fake of the two Graph calls above, so the proxy can be exercised end to end with no tenant, no delegated consent, and no network. It is not used by `cargo test` — the integration tests keep their own in-process mock — and it logs every request it receives, including the `Authorization` header, so a demo can show that the injected Graph token rather than the caller's inter-VM bearer is what reaches "Graph".

```sh
MOCK_LISTEN_ADDR=127.0.0.1:19094 cargo run --example mock_graph_server &
GRAPH_API_BASE=http://127.0.0.1:19094 cargo run
```

| Variable | Default | Purpose |
|---|---|---|
| `MOCK_LISTEN_ADDR` | `127.0.0.1:19094` | Where the fake listens; point `GRAPH_API_BASE` here. |
| `MOCK_DRAFT_ID_PREFIX` | `draft` | Prefix of the generated message ids. Ids are generated per request and the created draft is echoed back, so several scenarios can share one process. |
| `MOCK_EXPECTED_TOKEN` | `graph-placeholder` | The upstream token the in-test fake expects. A mismatch is logged, never refused. |

The fake refuses nothing but an unrouted path and never panics on an unexpected request: refusal is this proxy's job, and a mock that duplicated it would hide which component said no.

## Development

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
docker build -t localhost/m365/proxy-m365-write:v1 -f Containerfile .
```

Runtime variables are `INTER_VM_BEARER_SHA256`, `CLIMICROSOFT365_ACCESS_TOKEN`, and optionally `LISTEN_ADDR` and `GRAPH_API_BASE`. The Graph variable must contain an OpenShell placeholder, never a real token. Render `TENANT_ID` and namespace/service names in the example deployment files for the target environment. Never commit OAuth material or the inter-VM bearer.

Microsoft delegated consent needs `Mail.ReadWrite` to create drafts and `Mail.Send` to send them.
