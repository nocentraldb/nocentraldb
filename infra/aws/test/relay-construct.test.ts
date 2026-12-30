// The `Relay` construct in a stack of an app's own (NOC-417): the same
// relay as `RelayStack`, with its settings as the function's `NCDB_*`
// variables, and its WebSocket API open for the app's own `$connect`
// authorizer. The project's budget is not part of it, and its alarms come
// only when asked for. The Cognito example of docs/relay-deploy.md is
// synthesized here, so the guide shows code that works.

import { App, Stack } from "aws-cdk-lib";
import { Match, Template } from "aws-cdk-lib/assertions";
import { describe, expect, test } from "vitest";
import { CognitoProtectedRelay } from "../examples/cognito.ts";
import { Relay } from "../src/relay.ts";
import { flags, lambdaPackage } from "./support.ts";

const relayId = "5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e";
const account =
  "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

function appStack(): Stack {
  return new Stack(new App({ context: flags() }), "AppStack");
}

function relayIn(
  stack: Stack,
  settings = { relayId, allowedAccounts: [account] },
) {
  return new Relay(stack, "Relay", {
    stage: "beta",
    settings,
    lambdaPackage: lambdaPackage(),
  });
}

describe("in a stack of an app's own", () => {
  const stack = appStack();
  const relay = relayIn(stack);
  const template = Template.fromStack(stack);

  test("it holds the relay: nine tables, the bucket, the function, three routes and the sweep", () => {
    template.resourceCountIs("AWS::DynamoDB::GlobalTable", 9);
    template.hasResourceProperties("AWS::DynamoDB::GlobalTable", {
      TableName: "ncdb-beta-log",
    });
    template.resourceCountIs("AWS::S3::Bucket", 1);
    template.resourceCountIs("AWS::Lambda::Function", 1);
    template.resourceCountIs("AWS::ApiGatewayV2::Route", 3);
    template.hasResourceProperties("AWS::ApiGatewayV2::Stage", {
      StageName: "beta",
    });
    template.resourceCountIs("AWS::Events::Rule", 1);
  });

  test("its settings become the function's NCDB_* variables", () => {
    template.hasResourceProperties("AWS::Lambda::Function", {
      Environment: {
        Variables: {
          NCDB_RELAY_ID: relayId,
          NCDB_ALLOWED_ACCOUNTS: account,
          NCDB_TABLE_PREFIX: "ncdb-beta-",
          NCDB_BUCKET: Match.anyValue(),
          NCDB_CONNECTIONS_URL: Match.anyValue(),
        },
      },
    });
  });

  test("it adds no budget, no alarm and no topic of its own", () => {
    template.resourceCountIs("AWS::Budgets::Budget", 0);
    template.resourceCountIs("AWS::CloudWatch::Alarm", 0);
    template.resourceCountIs("AWS::SNS::Topic", 0);
  });

  test("it exposes the API, its stage, the $connect route, the function and the URL", () => {
    expect(relay.api.apiId).toBeDefined();
    expect(relay.stage.stageName).toBe("beta");
    expect(relay.connectRoute.routeKey).toBe("$connect");
    expect(relay.handler.functionName).toBeDefined();
    expect(relay.url).toBe(relay.stage.url);
  });
});

describe("its settings", () => {
  test("refuse a relay id that is not 32 lowercase hex digits", () => {
    expect(() =>
      relayIn(appStack(), { relayId: "XYZ", allowedAccounts: [account] }),
    ).toThrow("relayId is 32 lowercase hex digits");
  });

  test("refuse an allowed account that is not 64 lowercase hex digits", () => {
    expect(() =>
      relayIn(appStack(), { relayId, allowedAccounts: ["abc"] }),
    ).toThrow("an allowed account is 64 lowercase hex digits");
  });
});

describe("its alarms, when asked for", () => {
  test("its 23 alarms notify the topic it returns", () => {
    const stack = appStack();
    const topic = relayIn(stack).addAlarms();
    const template = Template.fromStack(stack);
    // The function's errors and throttles, the two sweep alarms, two on each
    // of the nine tables and one on the API (NOC-1007).
    template.resourceCountIs("AWS::CloudWatch::Alarm", 23);
    template.resourceCountIs("AWS::SNS::Topic", 1);
    const topicId = stack.getLogicalId(
      topic.node.defaultChild as import("aws-cdk-lib").CfnElement,
    );
    for (const alarm of Object.values(
      template.findResources("AWS::CloudWatch::Alarm"),
    )) {
      expect(alarm.Properties.AlarmActions).toEqual([{ Ref: topicId }]);
    }
  });
});

describe("its alarms on the tables and the API (NOC-1007)", () => {
  const stack = appStack();
  const topic = relayIn(stack).addAlarms();
  const template = Template.fromStack(stack);
  const topicId = stack.getLogicalId(
    topic.node.defaultChild as import("aws-cdk-lib").CfnElement,
  );
  const alarms = Object.values(
    template.findResources("AWS::CloudWatch::Alarm"),
  ).map((alarm) => alarm.Properties);
  type Query = {
    Id: string;
    Expression?: string;
    MetricStat?: {
      Metric: {
        MetricName: string;
        Namespace: string;
        Dimensions: { Name: string; Value: unknown }[];
      };
      Period: number;
      Stat: string;
    };
  };
  const queries = (alarm: { Metrics?: Query[] }): Query[] =>
    alarm.Metrics ?? [];
  const dimension = (query: Query, name: string) =>
    query.MetricStat?.Metric.Dimensions.find((d) => d.Name === name)?.Value;

  /// The operations the relay's AWS backend calls (crates/ncdb-relay-aws,
  /// crates/ncdb-relay-lambda).
  const operations = [
    "GetItem",
    "PutItem",
    "UpdateItem",
    "DeleteItem",
    "Query",
    "Scan",
    "BatchWriteItem",
    "TransactWriteItems",
  ];
  const tables = [
    "log",
    "changes",
    "spaces",
    "members",
    "person-keys",
    "uploads",
    "pairing",
    "files",
    "connections",
  ];
  const tableId = (name: string) => {
    const [id] =
      Object.entries(template.findResources("AWS::DynamoDB::GlobalTable")).find(
        ([, t]) => t.Properties.TableName === `ncdb-beta-${name}`,
      ) ?? [];
    return id;
  };

  /// The one alarm on the table `name` that reads `metric`.
  const tableAlarm = (metric: string, name: string) => {
    const found = alarms.filter((alarm) =>
      queries(alarm).some(
        (q) =>
          q.MetricStat?.Metric.MetricName === metric &&
          (dimension(q, "TableName") as { Ref?: string })?.Ref ===
            tableId(name),
      ),
    );
    expect(found).toHaveLength(1);
    return found[0];
  };

  const expectLikeTheFunctionsAlarms = (alarm: Record<string, unknown>) => {
    expect(alarm).toMatchObject({
      Threshold: 1,
      EvaluationPeriods: 1,
      ComparisonOperator: "GreaterThanOrEqualToThreshold",
      TreatMissingData: "notBreaching",
      AlarmActions: [{ Ref: topicId }],
    });
  };

  /// The alarm's metrics, and its expression that adds them up with a
  /// missing one counted as 0, so a data point of one is not lost to the
  /// others' missing data.
  const summedMetrics = (alarm: { Metrics?: Query[] }) => {
    const stats = queries(alarm).filter((q) => q.MetricStat);
    const [sum] = queries(alarm).filter((q) => q.Expression);
    expect(sum?.Expression).toBe(
      stats.map((q) => `FILL(${q.Id}, 0)`).join(" + "),
    );
    for (const q of stats) {
      expect(q.MetricStat).toMatchObject({ Period: 300, Stat: "Sum" });
    }
    return stats;
  };

  test("the list of tables here is every table of the relay", () => {
    const names = Object.values(
      template.findResources("AWS::DynamoDB::GlobalTable"),
    ).map((t) => t.Properties.TableName);
    expect(names.sort()).toEqual(tables.map((t) => `ncdb-beta-${t}`).sort());
  });

  test.each(tables)(
    "the table %s has an alarm on its throttled reads and writes (NOC-1008: B)",
    (name) => {
      const alarm = tableAlarm("ReadThrottleEvents", name);
      expectLikeTheFunctionsAlarms(alarm);
      const stats = summedMetrics(alarm);
      expect(stats.map((q) => q.MetricStat?.Metric.MetricName).sort()).toEqual([
        "ReadThrottleEvents",
        "WriteThrottleEvents",
      ]);
      for (const q of stats) {
        expect(q.MetricStat?.Metric.Namespace).toBe("AWS/DynamoDB");
        expect(q.MetricStat?.Metric.Dimensions).toEqual([
          { Name: "TableName", Value: { Ref: tableId(name) } },
        ]);
      }
    },
  );

  test.each(tables)(
    "the table %s has an alarm on its system errors, summed over every operation the relay calls",
    (name) => {
      const alarm = tableAlarm("SystemErrors", name);
      expectLikeTheFunctionsAlarms(alarm);
      const stats = summedMetrics(alarm);
      expect(stats.map((q) => dimension(q, "Operation")).sort()).toEqual(
        [...operations].sort(),
      );
      for (const q of stats) {
        expect(q.MetricStat?.Metric).toMatchObject({
          Namespace: "AWS/DynamoDB",
          MetricName: "SystemErrors",
        });
      }
    },
  );

  test("the WebSocket API's stage has an alarm on its server errors: execution and integration errors", () => {
    const [apiId] = Object.keys(
      template.findResources("AWS::ApiGatewayV2::Api"),
    );
    const found = alarms.filter((alarm) =>
      queries(alarm).some(
        (q) => q.MetricStat?.Metric.Namespace === "AWS/ApiGateway",
      ),
    );
    expect(found).toHaveLength(1);
    const alarm = found[0];
    expectLikeTheFunctionsAlarms(alarm);
    const stats = queries(alarm).filter((q) => q.MetricStat);
    expect(stats.map((q) => q.MetricStat?.Metric.MetricName).sort()).toEqual([
      "ExecutionError",
      "IntegrationError",
    ]);
    for (const q of stats) {
      expect(q.MetricStat).toMatchObject({ Period: 300, Stat: "Sum" });
      expect(dimension(q, "ApiId")).toEqual({ Ref: apiId });
      expect(dimension(q, "Stage")).toBe("beta");
    }
    const [sum] = queries(alarm).filter((q) => q.Expression);
    expect(sum?.Expression).toBe(
      stats.map((q) => `FILL(${q.Id}, 0)`).join(" + "),
    );
  });

  test("no alarm references more than the 10 metrics CloudWatch allows", () => {
    for (const alarm of alarms) {
      expect(
        queries(alarm).filter((q) => q.MetricStat).length,
      ).toBeLessThanOrEqual(10);
    }
  });
});

describe("the Cognito example of docs/relay-deploy.md", () => {
  const app = new App({ context: flags() });
  const stack = new CognitoProtectedRelay(app, "CognitoExample", {
    relayId,
    allowedAccounts: [account],
    userPoolId: "eu-central-1_EXAMPLE",
    userPoolClientId: "exampleclientid",
    lambdaPackage: lambdaPackage(),
    authorizerPackage: lambdaPackage(),
  });
  const template = Template.fromStack(stack);

  test("puts a Lambda authorizer on the relay's own $connect route, which reads the token from the query string", () => {
    template.resourceCountIs("AWS::ApiGatewayV2::Route", 3);
    template.hasResourceProperties("AWS::ApiGatewayV2::Authorizer", {
      AuthorizerType: "REQUEST",
      IdentitySource: ["route.request.querystring.token"],
    });
    const [authorizer] = Object.keys(
      template.findResources("AWS::ApiGatewayV2::Authorizer"),
    );
    template.hasResourceProperties("AWS::ApiGatewayV2::Route", {
      RouteKey: "$connect",
      AuthorizationType: "CUSTOM",
      AuthorizerId: { Ref: authorizer },
    });
    for (const route of ["$disconnect", "$default"]) {
      template.hasResourceProperties("AWS::ApiGatewayV2::Route", {
        RouteKey: route,
        AuthorizationType: "NONE",
      });
    }
  });

  test("the authorizer runs on Node.js 26", () => {
    template.hasResourceProperties("AWS::Lambda::Function", {
      Handler: "index.handler",
      Runtime: "nodejs26.x",
    });
  });

  test("the authorizer knows the user pool and its client, and its logs are kept 14 days", () => {
    template.hasResourceProperties("AWS::Lambda::Function", {
      Environment: {
        Variables: {
          USER_POOL_ID: "eu-central-1_EXAMPLE",
          USER_POOL_CLIENT_ID: "exampleclientid",
        },
      },
    });
    template.resourceCountIs("AWS::Logs::LogGroup", 2);
    template.allResourcesProperties("AWS::Logs::LogGroup", {
      RetentionInDays: 14,
    });
  });

  test("API Gateway may invoke the authorizer", () => {
    template.hasResourceProperties("AWS::Lambda::Permission", {
      Action: "lambda:InvokeFunction",
      Principal: "apigateway.amazonaws.com",
    });
  });
});
