# ZipWiz development

- Read [CONTRIBUTING.md](CONTRIBUTING.md) and the [shared Wiz instructions](https://github.com/BatchRouter/CoreWiz/tree/dev/AI/instructions) before making changes.
- Start work from the current official `dev`. Open pull requests into `dev` and promote reviewed changes by pull request to `main`. Keep release tags and their assets intact.
- Preserve the archive reader contract. Changes to path handling, metadata, codecs, and format versions need coverage through the real CLI or desktop entry point. Keep previously supported archives readable and keep extraction confined to the requested destination.
- Run the locked workspace checks in [CONTRIBUTING.md](CONTRIBUTING.md). Verify new platform and installer behavior through the corresponding native package workflow.
- Update the public download catalog only after the release artifacts, checksums, and product site are publicly reachable. Use the actual asset filenames and explicit tag URLs.

Before you change a window, start [live mode](https://github.com/BatchRouter/CoreWiz/blob/dev/AI/instructions/live.md), so that the person can see each change on the screen.
