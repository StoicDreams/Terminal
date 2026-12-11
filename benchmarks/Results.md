Median of 25 runs each, from starting the shell to its end, on Garuda Linux: pwsh 7.7.0, proxsh 0.1.3, run 2026-12-11 09:35. proxsh .ps1 translates the script each time it starts; proxsh .proxsh runs it translated beforehand.

| Benchmark | What it measures | pwsh | proxsh .ps1 | proxsh .proxsh | Faster (.ps1) | Faster (.proxsh) | Same output | Ran |
|---|---|--:|--:|--:|---|---|---|---|
| Files | Writing, listing, reading and deleting files in a temporary folder. | 581 ms | 12.9 ms | 12.8 ms | proxsh 45.1× | proxsh 45.4× | yes | 2026-12-11 09:35 |
| Functions | Calling functions, recursion included. | 989 ms | 27.8 ms | 27.0 ms | proxsh 35.5× | proxsh 36.6× | yes | 2026-12-11 09:35 |
| Json | Writing and reading JSON. | 274 ms | 7.8 ms | 7.2 ms | proxsh 35.2× | proxsh 38× | yes | 2026-12-11 09:35 |
| Loops | Counting loops, arithmetic and comparisons on numbers. | 466 ms | 90.0 ms | 89.9 ms | proxsh 5.2× | proxsh 5.2× | yes | 2026-12-11 09:35 |
| Maps | Counting with a map: adding keys, reading them, and listing them. | 282 ms | 29.5 ms | 29.4 ms | proxsh 9.5× | proxsh 9.6× | yes | 2026-12-11 09:35 |
| Pipelines | Filtering, mapping, sorting and measuring lists through the pipeline. | 1.49 s | 39.6 ms | 39.2 ms | proxsh 37.7× | proxsh 38× | yes | 2026-12-11 09:35 |
| Startup | Starting the shell and running one line: the cost every script and page block pays first. | 173 ms | 1.8 ms | 1.3 ms | proxsh 97.8× | proxsh 132.2× | yes | 2026-12-11 09:35 |
| Strings | Building, changing, splitting and joining text. | 267 ms | 12.5 ms | 11.9 ms | proxsh 21.4× | proxsh 22.5× | yes | 2026-12-11 09:35 |
