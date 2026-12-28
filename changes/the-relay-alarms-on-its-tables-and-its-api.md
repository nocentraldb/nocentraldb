---
type: feature
tickets: [NOC-1007, NOC-1008]
components: [relay]
---
## Problem
An operator of the relay on AWS heard nothing when DynamoDB throttled or failed a request of the relay, or when the WebSocket API failed to reach the relay's function. The function answers a member's message even when DynamoDB failed, so its error alarm stayed silent.

## Use
`addAlarms()` on the `Relay` construct now also adds, on the same SNS topic, with no new call:

- `TableThrottles-<table>` on each of the relay's tables: its throttled reads and writes in 5 minutes;
- `TableSystemErrors-<table>` on each table: its DynamoDB system errors in 5 minutes;
- `ApiServerErrors`: the WebSocket API stage's execution and integration errors in 5 minutes.

Each fires at a count of 1, like the function's alarms. They read 92 CloudWatch metrics, about 9.20 USD a month in eu-central-1; the project's own stack raises its budget from 20 to 30 USD a month. docs/relay-deploy.md lists every alarm.
