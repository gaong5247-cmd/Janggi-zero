# Janggi Zero 0.1 — experimental Korean chess engine

Independent Rust PUCT MCTS with a batched neural/rules worker. The long-term goal
is a strong self-play-trained janggi engine, not a port of Fairy-Stockfish's search.
No trained network is bundled yet.

## Build
```sh
cargo test
cargo build --release
```
Rust stable, edition 2021. Binary: `target/release/janggi-zero[.exe]`.
Install the matching [janggi-trainer](https://github.com/gaong5247-cmd/janggi-trainer) Python requirements first.

### Windows PowerShell
```powershell
$env:JZ_PYTHON = "python"
$env:JZ_WORKER = "C:\path\janggi-trainer\worker.py"
$env:JZ_MODEL = "C:\path\janggi-trainer\runs\champion.pt"
$env:JZ_DEVICE = "cuda"
.\target\release\janggi-zero.exe
```
On Linux set the equivalent environment variables. If no model is supplied,
the worker deliberately uses uniform priors and zero value for debugging only.
No GPU is required to build or to use CPU mode.

## Protocols (experimental)
- **UCI**: `uci`, `isready`, `position startpos|fen ... moves ...`,
  `go nodes N|movetime MS|wtime ... btime ...`, `stop`, `quit`.
  Janggi moves use files a–i and ranks 1–10, e.g. a10a9; a same-square
  king move is a pass.
- **UCCI / UCI-Cyclone**: `ucci` or `ucicyclone` then `uci`, zero-based
  ranks 0–9 as in Fairy-Stockfish's 10-rank dialects. UCCI `banmoves`
  is currently a final-choice filter, not a PUCT root mask.
- **CECP/XBoard**: `xboard`, `protover 2`, `variant janggi`, `new`,
  `setboard FEN`, `force`, `go`, `usermove`, `ping`,
  `undo`, `remove`; same-square pass encoded @@@@.
- **USI**: handshake and square conversion; use `position fen` or `startpos`.
  Arbitrary shogi SFEN and other variants are intentionally unsupported.
- Training RPC: `--rpc` accepts one JSON object per line:
  `{"positions":[{"fen":"...","moves":[]}],"visits":128,"noise":true,"seed":1}`
  and returns reports with sparse root visit counts, priors, value and best move.

This is a baseline, not full conformance. Clock allocation is basic, no ponder,
no opening book, no transposition table/tree reuse, no complete GUI compatibility
testing, no native game rules yet. `go depth` is an approximate visit budget,
not minimax depth. `go infinite` has a safety visit cap.

## Architecture
Rust manages independent trees, expansion, sign-correct value backup, root
visit reporting, and time/stop handling. All active games evaluate one leaf
each together for GPU batching. The trainer worker uses upstream GPL pyffish
solely for Janggi legal moves, FEN transitions and terminal results; it does
not use FSF alpha-beta search or evaluation during self-play. The complete
history is retained for repetition and bikjang.

GPL-3.0-or-later. Acknowledgments: [Fairy-Stockfish](https://github.com/fairy-stockfish/Fairy-Stockfish)
(rules via pyffish, external teacher); AlphaZero and [LCZero](https://github.com/LeelaChessZero/lc0)
(research inspiration). No source copied from LCZero. No upstream FSF source
was modified or redistributed here.
