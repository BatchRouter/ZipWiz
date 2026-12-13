# ZipWiz research and release evidence

The [public research page](https://batchrouter.github.io/ZipWiz/research/) links to two measurement series. The CoreWiz lab explored experimental encoders and measured stock tools. The ZipWiz v0.1.0 benchmark uses the CLI for complete archive creation and restore. Its receipts identify the measured executable and workload.

## Product release measurements

The [v0.1.0 CLI results](../site/research/release/index.html) show the five highest-scoring profiles and per-fixture archive sizes and timings. The [performance report](performance.md) describes the release configuration and fixtures. Retain the report together with the [individual trials](../evidence/performance.csv), [summary](../evidence/performance-summary.csv), [fixture identities](../evidence/performance-fixtures.json), and [host and tool provenance](../evidence/performance-host.json). Compare creation and restore times within a machine, benchmark lane and input. Compare encoded bytes only when the input, format framing and required archive metadata are accounted for.

Generate the public release tables from those receipts. Supply the tested CLI executable's SHA-256 to bind the reported timings to the intended build.

~~~sh
python -B scripts/site-sync-release-evidence.py --expect-cli-sha256 SHA256_OF_TESTED_CLI
~~~

## Research lab snapshot

The [CoreWiz research tree](https://github.com/BatchRouter/CoreWiz/tree/43f0ecd1dc7f4f589213ad23d0bfe585875acf11/research/zipwiz) owns the study, methods and experimental encoders. ZipWiz includes a checked-in, offline mirror of that revision and its raw evidence.

- [Interactive compression benchmark](../site/research/lab/combinations/benchmarks.html)
- [Top 5 and size, creation and restore winners](../site/research/lab/combinations/top5.html)
- [Measured layout and compressor combinations](../site/research/lab/combinations/combinations.html)
- [Scores across workloads](../site/research/lab/combinations/scores.html)
- [Software catalog and execution coverage](../site/research/lab/combinations/software.html)
- [Research protocol](../site/research/lab/combinations/protocol.md) and [fixture descriptions](../site/research/lab/combinations/fixtures.md)
- [Snapshot revision and file hashes](../site/research/lab/SNAPSHOT.json)

The lab evaluated archive size, creation and restore on inputs ranging from many small files to numeric records and source trees. Its results identified experiments to pursue, including more compact metadata, predictive numeric layouts and codec tuning. The archive formats and configurations in the lab remain tied to the recorded research binaries.

To reproduce the public mirror, run the following from the root of the ZipWiz repository with Python 3.12 and a CoreWiz checkout containing the pinned revision.

~~~sh
python -B scripts/site-sync-research.py /path/to/CoreWiz
~~~

The import retains the existing relative paths inside the research tree. It links references outside that tree to their pinned CoreWiz source and normalizes disposable frontend work directories to $WORKSPACE. The five public dashboards apply the ZipWiz site navigation to the pinned views. The SHA-256 manifest covers each preserved dashboard source under [snapshot-pages/](../site/research/lab/snapshot-pages/) with its original path key, as well as all other mirror files. Each dashboard offers its original HTML bytes for download.
