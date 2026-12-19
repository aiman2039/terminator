# Security Policy

## Report a vulnerability

Use GitHub private vulnerability reporting:

https://github.com/aiman2039/terminator/security/advisories/new

This link opens a private advisory. Only the maintainers can see it. Do not open a public issue for a vulnerability.

If private reporting is not available, open a draft security advisory in this repository. A dedicated security email is not configured yet. Replace this paragraph with a real contact address before you publish a formal security contact.

Include:

- the affected component and version or commit;
- the steps to reproduce the problem;
- the impact you expect;
- any proof-of-concept code or logs, with secrets removed.

Do not include real credentials, private keys, pairing links or terminal content in a report.

## Supported versions

The latest release and the current `master` branch get security fixes. Older releases are not supported.

## Security model and scope

Read [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md) for the trust boundaries, the relay metadata, the permission gate, terminal input, push messages, supply chain and managed policy. Read [`docs/ENTERPRISE_DEPLOYMENT.md`](docs/ENTERPRISE_DEPLOYMENT.md) for proxy, VPN and MDM deployment notes.

## Safe testing

Test on your own machines and data. Do not test against other users, other relays, or accounts you do not own. Use an isolated `TERMINATOR_DATA_DIR` for tests.
