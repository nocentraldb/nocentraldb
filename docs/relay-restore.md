# Restoring the relay

A restore brings the relay's tables back as they were at a point in time. Every change appended after that point is gone from the relay, though not from the members. So a restore always ends with the step `end-restore`, before the relay serves any request ([RFC 0007, "Restores and the relay epoch"](rfc/0007-relay.md#restores-and-the-relay-epoch)):

1. It re-applies every accepted shred in the restored log, so no person-key record survives that such a shred deleted. A provisional shred keeps its record until its finalize, as it did before the restore.
2. It draws a new relay epoch, last and once, so `done` means the restore is over.

Members then see the new epoch, pull every space from the start and push again every change the relay lacks. A restore costs every member one full pull of every space it belongs to.

**The relay does not refuse requests by itself while a restore is not ended.** You keep it closed: the self-hosted server stays stopped, and on AWS the stage stays throttled to zero, until `end-restore` reports `done`.

`end-restore` may run more than once. Deleting what is already gone changes nothing, so a run that stopped, failed or ran twice does no harm. Each `done` draws another epoch, which costs the members one more full pull.

## The self-hosted relay (SQLite)

1. **Stop the server.** Nothing may serve requests until step 4.
2. **Put the backup in place** of the database file that `--database` names. Copy the whole file, and leave no `-wal` or `-shm` file of the old database beside it.
3. **End the restore:**

   ```sh
   ncdb-relay end-restore --database /var/lib/ncdb-relay/relay.sqlite
   ```

   It prints one line, `end-restore: done, epoch <32 hex digits>, <n> spaces checked, <m> person-key records deleted`, and exits with 0. Any other exit means the restore is not ended: run it again. It refuses a path that holds no database.
4. **Start the server** as before.

## The relay on AWS

Point-in-time recovery keeps 35 days of every table. It never restores over an existing table: it writes a new one, which comes back without point-in-time recovery and without TTL. The steps below put the restored data back under the names the stack uses, `ncdb-<stage>-<name>`, so the stack and the function need no change. The examples use the stage `prod`. Each table is restored twice, which takes from minutes to hours depending on its size, and the relay stays closed throughout.

1. **Close the relay and stop the orphan sweep.** Throttle the stage to zero ([relay-deploy.md, section 4](relay-deploy.md#4-rollback)), and disable the hourly rule that runs the orphan sweep, which invokes the function directly and so passes the stage:

   ```sh
   aws apigatewayv2 update-stage --api-id <api id> --stage-name prod \
     --default-route-settings ThrottlingBurstLimit=0,ThrottlingRateLimit=0
   RULE=$(aws cloudformation describe-stack-resources --stack-name NoCentralDbRelay-prod \
     --query "StackResources[?ResourceType=='AWS::Events::Rule' && contains(LogicalResourceId, 'SweepOrphans')].PhysicalResourceId" \
     --output text)
   aws events disable-rule --name "$RULE"
   ```

   A connection that stays open gets no answers until step 7, and `epoch_changed` on its first pull after it. With the rule running, a sweep would fail while a table is deleted or being restored, and once the tables are back at `T` it would delete the frames of changes after `T`, which a later choice of `T` would then need (step 5).
2. **Pick one restore time** `T`, in UTC, and use it for every table.
3. **Restore a copy of each table at `T`.** Every table except `connections`: `log`, `changes`, `spaces`, `members`, `person-keys`, `uploads`, `pairing` and `files`. `connections` holds only live connections and stays as it is.

   ```sh
   T=2027-01-05T10:00:00Z
   TABLES="log changes spaces members person-keys uploads pairing files"
   for name in $TABLES; do
     aws dynamodb restore-table-to-point-in-time --source-table-name "ncdb-prod-$name" \
       --target-table-name "ncdb-prod-$name-at-t" --restore-date-time "$T" \
       --billing-mode-override PAY_PER_REQUEST
   done
   for name in $TABLES; do aws dynamodb wait table-exists --table-name "ncdb-prod-$name-at-t"; done
   ```

4. **Put each copy back under its table's name,** one table at a time. A copy has no point-in-time recovery, so it goes back through an on-demand backup of it. Deleting the original leaves DynamoDB's system backup of it, which you can restore for 35 days.

   ```sh
   name=log   # then each of the other tables
   arn=$(aws dynamodb create-backup --table-name "ncdb-prod-$name-at-t" \
     --backup-name "ncdb-prod-$name-at-t" --query BackupDetails.BackupArn --output text)
   until [ "$(aws dynamodb describe-backup --backup-arn "$arn" \
     --query BackupDescription.BackupDetails.BackupStatus --output text)" = AVAILABLE ]; do sleep 10; done
   aws dynamodb delete-table --table-name "ncdb-prod-$name"
   aws dynamodb wait table-not-exists --table-name "ncdb-prod-$name"
   aws dynamodb restore-table-from-backup --target-table-name "ncdb-prod-$name" \
     --backup-arn "$arn" --billing-mode-override PAY_PER_REQUEST
   aws dynamodb wait table-exists --table-name "ncdb-prod-$name"
   aws dynamodb update-continuous-backups --table-name "ncdb-prod-$name" \
     --point-in-time-recovery-specification PointInTimeRecoveryEnabled=true,RecoveryPeriodInDays=35
   ```

   For `uploads` and `pairing`, turn TTL back on as well:

   ```sh
   aws dynamodb update-time-to-live --table-name "ncdb-prod-$name" \
     --time-to-live-specification Enabled=true,AttributeName=ttl
   ```

   When every table is back, check that each has point-in-time recovery for 35 days (`aws dynamodb describe-continuous-backups`) and that `uploads` and `pairing` have TTL (`aws dynamodb describe-time-to-live`), then delete the copies `ncdb-prod-<name>-at-t` and their backups.
5. **Check the frames and the stored files.** The bucket is not versioned, so a table restore leaves S3 as it is.
   - **Frames.** A frame above 8 KiB lives in S3 under its log item's `frame_key`. An object without a log item belongs to a change appended after `T`. It stays while the sweep's rule is disabled, so a later `T` finds it again; once the rule runs again, the orphan sweep deletes it after a day, and the member that holds the change pushes it again in the new epoch, with its frame. A log item whose object is gone is different: the relay holds that change, so members answer `duplicate` and do not push the frame again, and no member can pull that space past that change until its frame is back in S3 under the same key. List such items before you open the relay:

     ```sh
     aws dynamodb scan --table-name ncdb-prod-log --output json \
       --projection-expression frame_key --filter-expression 'attribute_exists(frame_key)' \
       | jq -r '.Items[].frame_key.S' | while read -r key; do
         aws s3api head-object --bucket <bucket> --key "$key" >/dev/null 2>&1 || echo "missing: $key"
       done
     ```

     If it lists a key, do not open the relay until that frame is back under that key, for example from a member that holds the change. No tool does that yet (NOC-1009).
   - **Stored files.** The `files` table is restored with the others, and the objects under `files/` stay as they are: nothing in a restore deletes one, and the orphan sweep reads only `frames/`. A file committed after the restore time keeps its object but loses its row, so the relay answers `file_missing` for it; today nothing uploads it again on its own (NOC-1019).
6. **End the restore.** Invoke the function with the operator's event, as for the backfill in [relay-deploy.md, section 5](relay-deploy.md#5-backfill-the-control-only-index-once), where `FN` is found:

   ```sh
   aws lambda invoke --function-name "$FN" --cli-binary-format raw-in-base64-out \
     --payload '{"ncdb-relay":"end-restore"}' --log-type Tail \
     --query LogResult --output text /dev/null | base64 -d | grep '"restore":"end"'
   ```

   The last line is `{"restore":"end","phase":"end","spaces":…,"deleted":…,"state":"…",…}`. While `state` is `paused`, the run stopped before its time ran out: invoke it again with the `after` the line names, `--payload '{"ncdb-relay":"end-restore","after":"<32 hex digits>"}'`. The restore is ended when `state` is `done`; that line names the new `epoch`. A line with `"failed":true` counts as an error of the function, so the error alarm mails you: invoke it again with the last `after` you had, or without one.
7. **Open the relay and start the orphan sweep again.** Set the stage's limits back, for example to `ThrottlingBurstLimit=5000,ThrottlingRateLimit=10000`, and enable the rule you disabled in step 1:

   ```sh
   aws events enable-rule --name "$RULE"
   ```

## What it does not do

- Until a member that holds a shred appended after `T` reconnects, the relay serves the person-key record that shred deleted. The record is wrapped under a space key, so only members of the space can open it.
- The backups keep a shredded person-key record, wrapped, for up to 35 days ([relay-data-sheet.md](relay-data-sheet.md), "Backups").
- Nothing in the relay refuses requests during a restore; keeping it closed is the operator's step.
- A frame missing from S3 and a stored file committed after `T` are not put back by any tool yet (above, step 5).
