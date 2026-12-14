# Guides

> [!TIP]
> The full beginner-friendly documentation with screenshots, code samples, Polish translations (`pl/`), and dedicated AI agent documentation (`agentic/`) lives in the companion repository: **[natamodrz/hollow-star-os-docs](https://github.com/natamodrz/hollow-star-os-docs)**.

Three guides for people and AI agents. Each has the same technical content twice:

- **For people:** explanations and an example walked through step by step.
- **For AI agents:** a short checklist with exact commands, the files to change, what is forbidden
  and how to check the result.

| Guide | Read it when you want to |
|-------|--------------------------|
| [apps.md](apps.md) | write a new program with a window, put it on the disk or in a package (`.hspkg`) |
| [porting-linux.md](porting-linux.md) | build a C program from Linux or another Unix with `libdelta-posix` |
| [drivers.md](drivers.md) | support new hardware: write or port a driver that runs in Ring 3 |

The examples are real code in the repository and build in `./delta.sh ci`, so they cannot go out of
date: `apps/hello-window` (Rust, window), `apps/hello-c` and `apps/posix-test` (C),
`drivers/drv-rtc` (the smallest driver).

## Tools

| Command | What it does |
|---------|--------------|
| `tools/new-app.sh <Name> [--c]` | Copies `apps/hello-window` (or `apps/hello-c`) to `apps/<name>`, adds it to the workspace and to `apps/disk-apps.txt` |
| `tools/agent-check.sh [--full]` | rustfmt, `// SAFETY:` comments, version bump, forbidden files, docs reminders, host unit tests; `--full` also runs `./delta.sh ci` |
| `./delta.sh pack <out.hspkg> <manifest> <file>=<path> ...` | Makes a package (`tools/hspkg.py`) |
| `./delta.sh smoke` | Starts both architectures in QEMU without a window and checks the serial log |

## Rules that every guide assumes

- Read `AGENTS.md` first. Never run `./delta.sh run` from an agent; use `./delta.sh smoke` or
  `./delta.sh ci`.
- Every `unsafe` block has a `// SAFETY:` comment that says why it is sound.
- Every fix or feature raises `PATCH` in `Cargo.toml` and `tools/deltafs/Cargo.toml`, in the same
  commit.
- New folders go into `folder_structure.txt`; kernel and ABI changes into `docs/architecture.md`.
- Licenses: the project is GPL-3.0. Code under GPL-2.0 only (most Linux drivers) must not be
  copied in. Write such a driver again from the hardware documentation. MIT, BSD, Apache-2.0 and
  GPL-2.0-or-later code may be used with its notice kept.
