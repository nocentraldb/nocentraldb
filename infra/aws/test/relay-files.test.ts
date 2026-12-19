// The relay's resources for the spaces' file stores (RFC 0007, "Stored
// files", "How stored files go to S3"; NOC-852): the `files` table and a
// lifecycle rule that aborts multipart uploads left unfinished under
// `files/` for 7 days.

import { App, Stack } from "aws-cdk-lib";
import { Match, Template } from "aws-cdk-lib/assertions";
import { describe, test } from "vitest";
import { Relay } from "../src/relay.ts";
import type { RelaySettings } from "../src/relay-settings.ts";
import { flags, lambdaPackage } from "./support.ts";

const relayId = "5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e";

function template(settings: RelaySettings = { relayId, allowedAccounts: [] }) {
  const stack = new Stack(new App({ context: flags() }), "AppStack");
  new Relay(stack, "Relay", {
    stage: "beta",
    settings,
    lambdaPackage: lambdaPackage(),
  });
  return Template.fromStack(stack);
}

describe("the file stores", () => {
  const relay = template();

  test("the files table is keyed by space and file id", () => {
    relay.hasResourceProperties("AWS::DynamoDB::GlobalTable", {
      TableName: "ncdb-beta-files",
      KeySchema: [
        { AttributeName: "space", KeyType: "HASH" },
        { AttributeName: "id", KeyType: "RANGE" },
      ],
      BillingMode: "PAY_PER_REQUEST",
    });
  });

  test("the bucket aborts multipart uploads left unfinished under files/ for 7 days", () => {
    relay.hasResourceProperties("AWS::S3::Bucket", {
      LifecycleConfiguration: {
        Rules: Match.arrayWith([
          Match.objectLike({
            Prefix: "files/",
            Status: "Enabled",
            AbortIncompleteMultipartUpload: { DaysAfterInitiation: 7 },
          }),
        ]),
      },
    });
  });
});
