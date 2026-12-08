# Tests and checks

`make test` runs the Rust workspace's tests, the scripts' and the Python SDK's; the
pre-commit hook (see [README.md](../README.md)) adds fmt, clippy and coverage. This file
covers the checks with more to them.

## Shape detection

Shape detection is measured on test sheets: panel images whose outline and holes are known,
in [`tests/fixtures/detect`](../tests/fixtures/detect), each with a JSON file of what is on
it. `make evaluate-detection` prints, for each sheet, how every shape expected was found
(its kind, the fit picked to start with, and its errors of size and place in mm), then
compares the results with those recorded in `baseline.json`. It prints a summary: a row
per sheet (how many shapes were found right, offered but not picked first, of the wrong
kind or missing, and the largest errors), then the shapes to look at; `DETAILS=1` lists
every shape of every sheet instead. The check fails when a
result is worse than recorded (by more than 0.05 mm, a worse status, more shapes found
that nothing expected matches), and also when one is better, so that each improvement
shows in a change to the baseline. It is one of the tests, so `make test` and the
pre-commit hook run it too. After a change that improves detection, record the results
with `make evaluate-detection BASELINE=update` and commit `baseline.json` with it.

## Dependencies

`make check-dependencies` scans `Cargo.lock` for crates with a known vulnerability or a
malicious version, using [Trivy](https://trivy.dev) in a container. It uses Docker if
installed, otherwise Podman (`CONTAINER=podman` forces one), and fails if anything is
found. The Trivy image version is pinned in the Makefile (`TRIVY_VERSION`); raise it on
purpose rather than following `latest`. Its vulnerability database is cached in
`~/.cache/trivy`.
