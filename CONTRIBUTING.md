# Contributing to ZipWiz

Start feature and fix branches from `dev`. Open a pull request against `dev` and include the behavior it changes and the checks you ran. Maintainers promote reviewed changes from `dev` to `main` through a pull request.

Use the stable Rust toolchain named in the repository's CI workflow. Run these checks from the workspace root.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
```

For archive changes, test create, list, verify, and extraction through the CLI. Cover both complete restores and individual members when supported. Compare restored paths and file bytes with the original input. Use public or generated fixtures. Update the format documentation and compatibility vectors when a reader contract changes.

For website changes, run `python -B scripts/site-check.py --site-root PATH_TO_BUILT_SITE` after applying the shared DesignWiz layout. The check verifies the ZipWiz favicon on every page, the homepage link to the restore guide, and the guide's article and breadcrumbs against its heading and canonical URL. Edit the public [research dashboards](docs/research.md#research-lab-snapshot) in `site/research/lab/combinations/`. The importer preserves their page heads. Keep the original HTML in `snapshot-pages/` unchanged.

The [Wiz maintainers](https://github.com/orgs/BatchRouter/teams/wiz-maintainers) review community changes as code owners. Branch rules protect `dev` and `main`. The maintainer team's review exception applies through pull requests, and required CI applies to every pull request. Only authorized maintainers create `v*` tags from reviewed `main` commits. Open the public release and verify the published asset names and SHA-256 manifest before adding a release to StartWiz.

See the [shared Wiz development and release instructions](https://github.com/BatchRouter/CoreWiz/tree/dev/AI/instructions) for cross-project work.
