Median of 5 runs each, from starting the shell to its end, on Garuda Linux: pwsh 7.7.0, proxsh 0.1.2, run 2026-12-11 09:07. proxsh .ps1 translates the script each time it starts; proxsh .proxsh runs it translated beforehand.

| Benchmark | What it measures | pwsh | proxsh .ps1 | proxsh .proxsh | Faster (.ps1) | Faster (.proxsh) | Same output | Ran |
|---|---|--:|--:|--:|---|---|---|---|
| Files | Writing, listing, reading and deleting files in a temporary folder. | 603 ms | 12.4 ms | 14.0 ms | proxsh 48.8× | proxsh 43× | yes | 2026-12-11 09:07 |
| Functions | Calling functions, recursion included. | 952 ms | 25.2 ms | 30.2 ms | proxsh 37.8× | proxsh 31.6× | yes | 2026-12-11 09:07 |
| Json | Writing and reading JSON. | 278 ms | 8.9 ms | 8.4 ms | proxsh 31.3× | proxsh 33.2× | yes | 2026-12-11 09:07 |
| Loops | Counting loops, arithmetic and comparisons on numbers. | 438 ms | 90.9 ms | 83.2 ms | proxsh 4.8× | proxsh 5.3× | yes | 2026-12-11 09:07 |
| Maps | Counting with a map: adding keys, reading them, and listing them. | 325 ms | 32.5 ms | 32.3 ms | proxsh 10× | proxsh 10.1× | yes | 2026-12-11 09:07 |
| Pipelines | Filtering, mapping, sorting and measuring lists through the pipeline. | 1.43 s | 37.4 ms | 40.0 ms | proxsh 38.2× | proxsh 35.7× | yes | 2026-12-11 09:07 |
| Startup | Starting the shell and running one line: the cost every script and page block pays first. | 194 ms | 1.7 ms | 1.4 ms | proxsh 113.3× | proxsh 136.4× | yes | 2026-12-11 09:07 |
| Strings | Building, changing, splitting and joining text. | 305 ms | 14.3 ms | 13.4 ms | proxsh 21.4× | proxsh 22.8× | yes | 2026-12-11 09:07 |
