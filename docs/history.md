# Project history and working files

A project (`.review`) and a working file (`.changes`) are separate SQLite documents. Their application IDs are `RV2P` and `RV2W`. Both currently have schema version 1. Users can move either file while closed. Media stays external. A relative path uses the primary root unless the object also names a portable source folder.

## Project

The initial empty revision is the head of `main`. Every publication adds a snapshot of the full authored object graph with a fresh UUID, a parent revision, time, actor and message. Branches are movable references. Checkpoint names are unique and cannot be reassigned. Reading a revision evaluates that snapshot with its original object references. It does not change the working state. A project does not yet bundle external originals. Preserving exact historical media also requires keeping the matching source files.

## Working file

Checkout takes a specific revision ID and creates a new file without overwriting an existing one. The working file contains the project ID, base revision and snapshot, changed entries and a journal. Deleted entries have a null overlay value. Unchanged entries occupy no space in the overlay. Each accepted batch stores before and after values for affected objects. Undo moves the cursor backward and queues the step for redo. A fresh edit after undo starts a new path. Publishing starts a fresh undo range at the new revision.

Use the working token returned with a state for every write. An accepted write rotates the token, advances a generation counter and records the actor and affected object IDs. Undoing back to a previously seen picture also rotates the token. Use the generation to read events since a previous observation. Read the current snapshot again after a missed update or conflict. A detached working file can be inspected and edited without opening its project. Create a fresh checkout when independently identifiable alternatives are needed. A filesystem copy preserves the original working identity and history.

## Publication

Publication requires a matching project, the exact checked-out base, a current working token and the target branch still pointing at that base. The editor appends the revision and resets the working file together in one [SQLite transaction across attached databases](https://www.sqlite.org/lang_attach.html). Both files use on-disk rollback journals with full synchronization. Other journal modes are rejected for writing. A new branch from the previous base allows a divergent edit to be published intact.

The integration tests exercise two competing writers, a stale branch, a detached copy, restart across undo and redo, selective restoration, wrong project detection, byte-for-byte read-only access and a database error between branch advancement and the working-file reset. A simulated database error does not measure resilience to hardware failure.

## Media matching

Use a stable folder ID for each external directory. The private mapping lives on the machine and is shared by every working file with the same project ID. Moving a folder leaves the snapshots, source identities, edit log, working token and undo pointer unchanged. Reopening a historical state resolves the folder ID through this same mapping. An individual file move within or between directories can change the saved relative locator and requires an explicit relink. Older states keep their previous locators.

Folder settings use a separate generation. Both edit and mapping tokens protect an import chosen from external files. A writer locks the mapping only during the final database write. Listing and checking the files leave the editor free to accept other changes. No directory mapping or local path is accepted from a shared document. See [connecting a folder](agent.md#connect-a-recording-folder).

Opening a recording in a different local folder should retain its ID and every clip and shot. Preserve portable relative locators and optional source identity in the project. An import takes a bounded sample by default. A quick comparison checks size, header, trailer and evenly spaced windows. It can miss changes outside those windows. Full verification compares a stored full SHA-256 digest. Missing or changed media must remain inspectable. Loading a different file under the same name should not silently replace a sampled source.

Test matched and mismatched locations, wrong lengths, header changes, unsampled changes, unreadable files, and relocation during identity checks. Check that a failed import or relocation leaves the working token unchanged. The bounded read algorithm comes from V1's resource sampler. It depends only on a seekable byte stream and a length. Storage, linking and cache validation are V2 responsibilities.
