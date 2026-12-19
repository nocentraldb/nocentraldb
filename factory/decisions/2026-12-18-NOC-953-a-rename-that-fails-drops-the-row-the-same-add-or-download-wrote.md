# 2026-12-18 · NOC-953 · A rename that fails drops the row the same add or download wrote

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: An add or a download writes the file's row before the file takes its name. When the rename fails, it drops that row again before it returns the error, so `stored_files` holds a row only for a file the store holds whole while the app runs, not only after its next open. It drops only a row it wrote itself; a row that was there before stays, and the next open reconciles it.
- Instead of: leaving the row until the next open drops it.
- Topics: rfc-0022, files
