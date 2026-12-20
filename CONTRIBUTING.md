# Contributing to MantisCAD

The easiest way to reproduce a design-review problem is with the public
[pendant or façade samples](docs/review/README.md). They cover the Rhino,
Grasshopper, and browser review workflows. For a problem in the parametric
editor instead, try the tower example in the [README](README.md#english-quick-start).

## Report a problem

Include the MantisCAD version or commit, the host (desktop, browser, Rhino,
or Grasshopper), and the shortest sequence that reproduces the issue.
Describe what you expected to see and what you actually saw. For a review
comparison, include which revisions you selected and whether you used the
side-by-side or overlay view.

Use a public sample or a minimal file you can share. A review export can
contain earlier geometry, notes, and display names, not just the visible
revision. Inspect the full history before attaching it, and never include
your local signing key. For a security concern, follow [SECURITY.md](SECURITY.md).

## Check a change locally

Use Rustup so the checkout picks up the pinned version and components from
[`rust-toolchain.toml`](rust-toolchain.toml). Run these from the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

For browser changes, also run
`cargo check --locked -p mantis-app --target wasm32-unknown-unknown`.
The [CI workflow](.github/workflows/ci.yml) lists the Ubuntu system
dependencies and the complete web build. For changes to the Rhino plug-in,
see the [Rhino guide](docs/RHINO_REVIEW.md) and
[Rhino workflow](.github/workflows/rhino.yml).

In a pull request, include the behavior change and the checks you actually
ran. If you couldn't verify a host or platform, say so. For a UI change,
describe how to reproduce it with a sample or include a screenshot.
