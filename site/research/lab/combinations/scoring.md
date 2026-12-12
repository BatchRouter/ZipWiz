# How the relative scores work

The [benchmark explorer](benchmarks.html#programs) ranks settings and programs for one measured fixture at a time. [Scores across workloads](scores.html) compares one fixed setting per program across all fixtures listed for that measurement series. Both show a relative score on a 0–100 scale and retain the weighted utility from which it was calculated.

## Weighted utility

Within one measurement series and one exact input, take the best observed value for each metric across qualifying profiles. Divide that value by each profile's corresponding observation.

| Component | Fraction used |
| --- | --- |
| Size | Smallest complete archive bytes ÷ this profile's archive bytes |
| Create | Fastest median creation time ÷ this profile's median creation time |
| Restore | Fastest median restore time ÷ this profile's median restore time |

Take the weighted geometric mean of the three fractions and multiply by 100. For the balanced preset this is `100 × size_fraction^0.50 × create_fraction^0.25 × restore_fraction^0.25`. A component with zero weight drops out. A result twice as large as the smallest archive, with the fastest median creation and restore, has a balanced utility of 70.7. Its relative score depends on the best and worst eligible utilities in the ranking.

| Preset | Size | Create | Restore |
| --- | ---: | ---: | ---: |
| Balanced | 50% | 25% | 25% |
| Fast creation | 25% | 55% | 20% |
| Frequent restore | 45% | 10% | 45% |
| Smallest | 100% | 0% | 0% |

## Relative score and ranks

For each ranking, the score is `100 × (utility − lowest utility) ÷ (highest utility − lowest utility)`. The leader receives 100 and the lowest receives 0. If every eligible entry ties, all receive 100. Ties share a position, so two programs tied for first are followed by third place. Ranking uses unrounded values, with a floating-point tolerance for equivalent values.

- **Profile ranking** uses every eligible setting in the matched comparison, with endpoints calculated across those settings.
- **Program ranking** takes the highest-utility setting for each distinct program and calculates its endpoints across those program leaders. A single eligible program is shown as unranked.

The preset may select a different setting for the same program. Changing the size or speed weights changes the ranking. The measured times and archive sizes remain the observations behind each score.

## Matching the measurements

Timed rankings require a complete, verified round trip, at least two measured trials, positive input and output sizes, and positive create and restore medians. A profile comparison needs at least two distinct settings. The measurement series, fixture and input byte count identify the comparison set. Program rankings also require a canonical program identity eligible for the program leaderboard. Extract-only results and shell-engine coverage are outside both timed rankings. The explorer's separately labeled size-only comparisons use byte counts and their own matching set.

The series boundaries keep filesystem create/extract workflows, in-memory codec experiments and encoding an already-built TAR in their own timing comparisons. Display filters do not change the reference set. The CSVs cover verified round trips with recorded create and restore times. [Benchmark qualification protocol](../benchmark.md)

## Across workloads

For each series, a setting must have an eligible result on every listed fixture. Its program, profile ID, output format and recorded executable hash must match across those results. Stream measurements can feed the same codec profile a raw single file or a prebuilt PAX TAR for a tree. The format column shows both when that happens. The setting key ignores the `TAR + ` prefix only when the receipt records prebuilt PAX TAR input.

Take the unweighted geometric mean of each setting's **unrounded utilities** across the matched fixtures. Each fixture has equal weight regardless of byte count. Then choose the fixed setting with the highest aggregate utility for each program. Apply the 0–100 normalization last, independently for programs and profiles.

The stock archive sweep schedules six of its 19 profiles for enwik8. Its published per-fixture comparison includes enwik8, and its aggregate uses the ten fixtures scheduled with the broader roster. The WinRAR head-to-head completed all six profiles on all 11 fixtures, so that aggregate includes enwik8. Other series list the fixtures used and count profiles without full coverage.

The Windows program finals top five uses this rule and reports the number and names of the fixtures covered. A program's selected setting stays fixed across those fixtures for the selected preset.

## CSV exports

- [Profile scores](results/scores.csv) gives each eligible profile's observations, component points, four relative scores, and four unrounded utility values in the columns ending in `utility`.
- [Program scores](results/program-scores.csv) gives one row per program, fixture, series and preset with the selected setting, relative score, unrounded utility and rank position. Empty position and score cells identify an unranked single-program comparison.

The score depends on the measured field and settings on this machine. A different set of contenders can change the endpoints, and small timing gaps can reverse on a later run. Archive features, random-access performance, memory and energy are outside the weighted utility.
