Median of 5 runs each, from starting the shell to its end, on Garuda Linux: pwsh 7.7.0, proxsh 0.1.0, run 2026-12-10 16:02.

| Benchmark | What it measures | pwsh | proxsh | Faster | Same output | Ran |
|---|---|--:|--:|---|---|---|
| Files | Writing, listing, reading and deleting files in a temporary folder. | 593 ms | 10.6 ms | proxsh 56.1× | yes | 2026-12-10 16:02 |
| Functions | Calling functions, recursion included. | 953 ms | 20.6 ms | proxsh 46.3× | yes | 2026-12-10 16:02 |
| Json | Writing and reading JSON. | 284 ms | 8.0 ms | proxsh 35.5× | yes | 2026-12-10 16:02 |
| Loops | Counting loops, arithmetic and comparisons on numbers. | 532 ms | 100.0 ms | proxsh 5.3× | yes | 2026-12-10 16:02 |
| Maps | Counting with a map: adding keys, reading them, and listing them. | 301 ms | 43.4 ms | proxsh 6.9× | yes | 2026-12-10 16:02 |
| Pipelines | Filtering, mapping, sorting and measuring lists through the pipeline. | 1.46 s | 41.1 ms | proxsh 35.6× | yes | 2026-12-10 16:02 |
| Startup | Starting the shell and running one line: the cost every script and page block pays first. | 197 ms | 1.5 ms | proxsh 128.8× | yes | 2026-12-10 16:02 |
| Strings | Building, changing, splitting and joining text. | 286 ms | 14.2 ms | proxsh 20.2× | yes | 2026-12-10 16:02 |
