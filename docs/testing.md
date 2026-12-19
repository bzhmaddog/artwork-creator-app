# Tests and checks

`make test` runs the Rust workspace's tests, the scripts' and the Python SDK's; the
pre-commit hook (see [README.md](../README.md)) adds fmt, clippy and coverage. This file
covers the checks with more to them.

## Shape detection

Shape detection is the [shapes-detect](https://github.com/bzhmaddog/shapes-detect) crate's;
its repository measures it on its test sheets, with `make evaluate`.

## Dependencies

`make check-dependencies` scans `Cargo.lock` for crates with a known vulnerability or a
malicious version, using [Trivy](https://trivy.dev) in a container. It uses Docker if
installed, otherwise Podman (`CONTAINER=podman` forces one), and fails if anything is
found. The Trivy image version is pinned in the Makefile (`TRIVY_VERSION`); raise it on
purpose rather than following `latest`. Its vulnerability database is cached in
`~/.cache/trivy`.
