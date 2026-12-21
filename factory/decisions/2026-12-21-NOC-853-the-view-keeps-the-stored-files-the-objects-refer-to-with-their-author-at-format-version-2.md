# 2026-12-21 · NOC-853 · The view keeps the stored files the objects refer to, with their author, at format version 2

- Decided by: pm, 2026-12-21, NOC-853
- Why: `OpenOptions::files(FilePolicy::All)` must know every stored file its spaces refer to, and `FileState::Damaged { author }` must name the member who wrote a file, for any reference. The view gains the table `file_references`, kept by the fold and by a rebuild:
  1. The view format version stays 2. RFC 0006 decided so for `confirmed_accounts`: at 3 every older core would refuse the file, although nothing in it changed for that core. The table is added with `CREATE TABLE IF NOT EXISTS` and filled from the objects' states. Against rows that go stale after a downgrade, `meta` records the state of the fold up to which the table was last kept; an open that finds it differing from the view's state, because an older core folded since, fills the table once anew. The marker the change takes: the highest local position of `log` under `file_references_log`, which every append writes again, and the hash of the model the rows were read by under `file_references_model`.
  2. A deleted object's rows are removed; a restore adds them again through the fold.
  3. Of a personal field, only the value this member reads is kept.
  4. `File.author` is replaced: `Damaged` reads the author from the table. When one file has several references, as when a member writes a file it read into a second field, `file_author(space, file_id)` names the author of the reference that first named the file in the fold, the member who uploaded it; the table keeps the fold's order for that, as the change's local position in `log`.
  Under `FilePolicy::All`, a file `release` deleted is loaded again on the next pass, as RFC 0022 says.
- Instead of: raising the view format version to 3; keeping a deleted object's rows; leaving personal fields out; keeping `File.author` beside the table.
- Topics: rfc-0006, rfc-0022, files, format
