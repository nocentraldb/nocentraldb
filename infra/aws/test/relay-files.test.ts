// The relay's resources for the spaces' file stores (RFC 0007, "Stored
// files", "How stored files go to S3"; NOC-852): the `files` table, a
// lifecycle rule that aborts multipart uploads left unfinished under
// `files/` for 7 days, and the operator's file limit as `NCDB_FILE_BYTES`
// (RFC 0015, "Stored file bytes").

import { App, Stack } from "aws-cdk-lib";
import { Match, Template } from "aws-cdk-lib/assertions";
import { describe, expect, test } from "vitest";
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

  test("the operator's file limit becomes NCDB_FILE_BYTES, and none sets none", () => {
    const limited = template({
      relayId,
      allowedAccounts: [],
      fileBytes: 10 * 2 ** 30,
    });
    limited.hasResourceProperties("AWS::Lambda::Function", {
      Environment: {
        Variables: Match.objectLike({ NCDB_FILE_BYTES: "10737418240" }),
      },
    });
    relay.hasResourceProperties("AWS::Lambda::Function", {
      Environment: {
        Variables: Match.not(
          Match.objectLike({ NCDB_FILE_BYTES: Match.anyValue() }),
        ),
      },
    });
  });

  test("a file limit that is no whole number of bytes is refused", () => {
    for (const fileBytes of [-1, 1.5]) {
      expect(() =>
        template({ relayId, allowedAccounts: [], fileBytes }),
      ).toThrow("fileBytes is a whole number of bytes");
    }
  });
});
