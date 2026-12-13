# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.2.x` | Yes |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues, discussions, or pull requests.**

Instead, report vulnerabilities privately using [GitHub Private Vulnerability Reporting](https://github.com/shimizu-takahiro/order/security/advisories/new) on this repository (**Security → Advisories → Report a vulnerability**).

Include as much detail as possible to help reproduce and assess the issue quickly:

- Affected Order version and Windows 11 build
- Exact reproduction steps or proof-of-concept
- Affected trust boundary (e.g., Tauri IPC capability, vault path containment, command/script launch review, URL/page fetch, or ACP agent permissions)
- Suggested remediation, if you have one

We aim to acknowledge reports promptly, coordinate a fix before public disclosure, and credit reporters in the advisory unless anonymity is requested.

## Security Model & Trust Boundaries

Order is a local Windows 11 desktop application that intentionally refuses to run elevated. Its security model enforces the following boundaries:

- **Per-window Tauri capabilities:** `launcher`, `popup`, and `settings` windows have strictly separated IPC permissions verified on every CI run (`npm run check:commands`).
- **Vault containment:** Note and attachment writes validate every path component against traversal (`..`), Windows device names, and symlinks/junctions that escape the vault root (`within()`), and publish atomically with backup recovery.
- **Explicit launch & script review:** Local executables, trusted script folders, external attachment handoffs, `{clipboard}` / `{selection}` capture, and `OPEN` targets require explicit user confirmation in the reviewed context.
- **Network safety:** `NOTE` page-text preview only fetches public `https://` targets, rejects private/loopback/link-local addresses across redirects, does not reuse browser cookies, and enforces strict timeout and size limits.
- **Agent permissions:** ACP permission requests and structured forms are scoped to a single thread, turn, and request ID, and default to `ask` (or user-configured `deny-requests`). Note that an underlying CLI may still execute tools you have pre-authorized in that CLI's own configuration.
- **Release verification:** Unsigned releases ship with `SHA256SUMS`, `THIRD-PARTY-NOTICES.txt`, and a CycloneDX SBOM (`sbom.cdx.json`) so users can verify download integrity.
