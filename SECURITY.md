# Security policy

Lattice is a native Rust desktop UI engine. It is early software and has not had an independent security audit.

## Reporting a vulnerability

Do not open a public issue, discussion, or pull request for a security problem. Use GitHub private vulnerability reporting by opening the repository Security tab and choosing Report a vulnerability.

### What to include

- What an attacker gains, in one sentence.
- Minimal steps or input to reproduce the issue.
- The commit hash, operating system, and Rust toolchain version you tested.

### What not to include

Never send real passwords, vault data, tokens, or personal data. Use fictional data in every reproduction.

### What happens next

- We acknowledge reports within 5 working days.
- We provide an assessment and planned timeline within 10 working days.
- We notify you when a fix ships and credit you unless you prefer otherwise.

## Scope

In scope:

- Leakage of `Secret` or masked password field values into logs, debug output, accessibility trees, IME surrounding text, change logs, layout caches, or GPU buffers, uniforms, mask atlas keys, and object labels.
- Memory safety violations, panics, or unbounded resource consumption triggered by untrusted CSS, HTML, SVG, font files, or input events.
- Wayland clipboard or transfer bugs that expose secret payloads with the wrong hint or outside the requested transfer.

Out of scope:

- Issues that require already having arbitrary code execution inside the host Rust process.
- Unsupported CSS properties that emit diagnostics and fall back without crashing.
