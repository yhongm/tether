# Security Policy / 安全策略

## Supported Versions / 支持版本

| Version | Supported |
|---------|-----------|
| `0.1.x` | Yes |

## Security Architecture / 安全设计说明

- **SSH Host Key Verification**: Tether checks remote host fingerprints against `~/.ssh/known_hosts`. Mismatched keys are rejected by default.
- **Credential Vault**: Saved SSH passwords are encrypted at rest using **AES-256-GCM** with a per-user `master.key` stored alongside the application configuration. Private key authentication only stores the file path, never the key contents.
- **OSC Safety**: `OSC 777;tether-view` inline payloads are capped in memory (6 MiB Base64) to prevent unbounded allocations.
- **Local Config**: `connections.toml` and `master.key` should remain readable only by your user account. Do **not** commit real passwords, private keys, or `master.key` to version control.

## Reporting a Vulnerability / 报告安全漏洞

Please **do not** open a public GitHub issue for security vulnerabilities.  
Instead, report security issues privately through GitHub **Security Advisories** (or contact the repository maintainers directly) with:

- A clear description of the vulnerability and potential impact
- Steps to reproduce or a minimal proof of concept
- Affected OS / Tether version

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.
