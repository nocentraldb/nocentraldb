---
type: feature
tickets: [NOC-1090]
components: [relay]
---
## Problem
The relay's CDK construct was pinned to an `aws-cdk-lib` that has no Node.js 26 runtime, so an app's stack around it could not run its own Lambda functions, such as an authorizer, on Node.js 26.

## Use
If your stack uses the `Relay` construct, set `aws-cdk-lib` to 2.280.0, the version `infra/aws/package.json` now pins; `constructs` stays at 10.8.1. The template of the relay itself does not change. Your own functions can then use `Runtime.NODEJS_26_X`, as the Cognito example in `infra/aws/examples/cognito.ts` does.
