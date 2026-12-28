// The relay on AWS as a construct an app puts into a stack of its own
// (NOC-417), as RFC 0007, "The AWS backend", describes it: one WebSocket
// API in front of one Lambda function, which runs the relay core on
// DynamoDB and S3. `RelayStack` is the project's own deployment of it.
//
// - The WebSocket API: the routes `$connect`, `$disconnect` and `$default`,
//   one stage. The relay admits anyone who can open a connection; an app
//   protects the endpoint with its own authorizer on `connectRoute`
//   (docs/relay-deploy.md, "Protect the endpoint").
// - The function: Rust on arm64 with 256 MB, the binary of
//   crates/ncdb-relay-lambda, built by cargo-lambda into `bootstrap`. Its
//   settings are `NCDB_*` variables (./relay-settings.ts), and its logs are
//   kept 14 days, or the longer period of `logRetentionDays` (NOC-532).
// - The tables, on demand, with point-in-time recovery for 35 days:
//   - RFC 0007's `log`, `changes`, `spaces`, `members` and `person-keys`;
//   - NOC-270's `uploads` (no `tokens`: behind API Gateway the URLs of
//     large changes are presigned S3 URLs; NOC-295, NOC-303);
//   - RFC 0019's `pairing`, the accounts' pairing mailboxes, with its TTL
//     ("In the backend"; NOC-731);
//   - `connections`, with its TTL and indexes, one of them on the mailbox
//     a connection follows;
//   - RFC 0007's `files`, the committed files of the spaces' file stores
//     (NOC-852).
//   Their keys are those the backend creates in tests (ncdb_relay_aws::schema,
//   ncdb_relay_lambda::dynamo).
// - The bucket: all public access blocked, S3-managed encryption, no
//   versions, TLS only, uploads deleted after a day, multipart uploads of
//   stored files left unfinished aborted after 7 days, and CORS for any
//   origin (NOC-245 A).
// - A rule that runs the orphan sweep every hour in bounded runs.
// - On `addAlarms`: alarms on the function's errors and throttles, one when
//   a sweep run starts and never ends (NOC-290), one when no pass completed
//   in two days (NOC-293), two on each table, its throttled reads and writes
//   and its system errors, and one on the API stage's server errors
//   (NOC-1007).

import { Duration, RemovalPolicy } from "aws-cdk-lib";
import {
  WebSocketApi,
  type WebSocketRoute,
  WebSocketStage,
} from "aws-cdk-lib/aws-apigatewayv2";
import { WebSocketLambdaIntegration } from "aws-cdk-lib/aws-apigatewayv2-integrations";
import {
  Alarm,
  ComparisonOperator,
  type IMetric,
  MathExpression,
  type Metric,
  TreatMissingData,
} from "aws-cdk-lib/aws-cloudwatch";
import { SnsAction } from "aws-cdk-lib/aws-cloudwatch-actions";
import {
  type Attribute,
  AttributeType,
  ProjectionType,
  TableV2,
} from "aws-cdk-lib/aws-dynamodb";
import { Rule, RuleTargetInput, Schedule } from "aws-cdk-lib/aws-events";
import { LambdaFunction as LambdaTarget } from "aws-cdk-lib/aws-events-targets";
import {
  Architecture,
  Code,
  Function as LambdaFunction,
  Runtime,
} from "aws-cdk-lib/aws-lambda";
import { FilterPattern, LogGroup, MetricFilter } from "aws-cdk-lib/aws-logs";
import {
  BlockPublicAccess,
  Bucket,
  BucketEncryption,
  HttpMethods,
} from "aws-cdk-lib/aws-s3";
import { Topic } from "aws-cdk-lib/aws-sns";
import { Construct } from "constructs";
import {
  logRetention,
  type RelaySettings,
  relayEnvironment,
} from "./relay-settings.ts";

/// What a relay is built from.
export interface RelayProps {
  /// The stage, which names the tables (`ncdb-<stage>-log` …), the API and
  /// its stage. Table names are fixed, so two relays in one account and
  /// region need two stages.
  readonly stage: string;
  /// What the relay itself is told (./relay-settings.ts).
  readonly settings: RelaySettings;
  /// The directory of the function's built package, which holds `bootstrap`.
  readonly lambdaPackage: string;
}

const binary = (name: string): Attribute => ({
  name,
  type: AttributeType.BINARY,
});

/// The DynamoDB operations the relay's AWS backend calls
/// (crates/ncdb-relay-aws, crates/ncdb-relay-lambda). DynamoDB counts
/// system errors per operation; a table's alarm on them sums these eight,
/// within the 10 metrics CloudWatch allows an alarm.
const OPERATIONS = [
  "GetItem",
  "PutItem",
  "UpdateItem",
  "DeleteItem",
  "Query",
  "Scan",
  "BatchWriteItem",
  "TransactWriteItems",
];

/// The sum of `metrics`, with a missing one counted as 0, so a data point of
/// one metric is not lost for want of the others'.
const sumOf = (metrics: Record<string, Metric>, period: Duration) =>
  new MathExpression({
    expression: Object.keys(metrics)
      .map((id) => `FILL(${id}, 0)`)
      .join(" + "),
    usingMetrics: metrics,
    period,
  });

export class Relay extends Construct {
  /// The WebSocket API, for the app's own authorizer and settings.
  readonly api: WebSocketApi;
  /// The API's one stage; its `url` is the relay's URL.
  readonly stage: WebSocketStage;
  /// The `$connect` route, where an app attaches its authorizer.
  readonly connectRoute: WebSocketRoute;
  /// The relay's function.
  readonly handler: LambdaFunction;
  /// The function's logs: one fixed JSON line per invocation, no content.
  readonly logGroup: LogGroup;
  /// The relay's URL, `wss://…/<stage>`, which an app opens its database with.
  readonly url: string;
  /// The tables, by their names without the stage's prefix, for the alarms.
  private readonly tables: Map<string, TableV2> = new Map();

  constructor(scope: Construct, id: string, props: RelayProps) {
    super(scope, id);
    const environment = relayEnvironment(props.settings);
    const prefix = `ncdb-${props.stage}-`;

    // Every table: on demand, point-in-time recovery for 35 days (RFC 0007,
    // "Restores and the relay epoch"), and kept when the stack goes.
    const table = (
      name: string,
      partitionKey: Attribute,
      sortKey?: Attribute,
      timeToLiveAttribute?: string,
    ): TableV2 =>
      new TableV2(this, `Table-${name}`, {
        tableName: `${prefix}${name}`,
        partitionKey,
        ...(sortKey ? { sortKey } : {}),
        ...(timeToLiveAttribute ? { timeToLiveAttribute } : {}),
        pointInTimeRecoverySpecification: {
          pointInTimeRecoveryEnabled: true,
          recoveryPeriodInDays: 35,
        },
        removalPolicy: RemovalPolicy.RETAIN,
      });

    const tables = [
      table("log", binary("space"), {
        name: "position",
        type: AttributeType.NUMBER,
      }),
      table("changes", binary("space"), binary("change")),
      table("spaces", binary("space")),
      table("members", binary("space"), binary("member")),
      table("person-keys", binary("space"), binary("id")),
      table("uploads", binary("id"), undefined, "ttl"),
      table("pairing", binary("identity"), binary("item"), "ttl"),
      table("files", binary("space"), binary("id")),
    ];
    // NOC-660: the control-only index. Only a control item carries
    // control_position, so the index holds the control items alone, with
    // every attribute, and `keys` reads them without reading the sealed
    // ones. A log written before it is backfilled by invoking the function
    // with {"ncdb-relay":"index-controls"} (docs/relay-deploy.md).
    tables[0]?.addGlobalSecondaryIndex({
      indexName: "controls",
      partitionKey: binary("space"),
      sortKey: { name: "control_position", type: AttributeType.NUMBER },
      projectionType: ProjectionType.ALL,
    });
    const members = tables[3];
    members?.addGlobalSecondaryIndex({
      indexName: "by_member",
      partitionKey: binary("member"),
      sortKey: binary("space"),
      projectionType: ProjectionType.INCLUDE,
      nonKeyAttributes: ["current"],
    });
    const connections = table(
      "connections",
      { name: "connection", type: AttributeType.STRING },
      { name: "item", type: AttributeType.STRING },
      "ttl",
    );
    connections.addGlobalSecondaryIndex({
      indexName: "by_space",
      partitionKey: binary("space"),
      projectionType: ProjectionType.ALL,
    });
    connections.addGlobalSecondaryIndex({
      indexName: "by_member",
      partitionKey: binary("member"),
      projectionType: ProjectionType.INCLUDE,
      nonKeyAttributes: ["expires_at"],
    });
    connections.addGlobalSecondaryIndex({
      indexName: "by_mailbox",
      partitionKey: binary("mailbox"),
      projectionType: ProjectionType.INCLUDE,
      nonKeyAttributes: ["expires_at"],
    });
    tables.push(connections);
    for (const t of tables) {
      const name = t.node.id.replace(/^Table-/, "");
      this.tables.set(name, t);
    }

    const bucket = new Bucket(this, "Frames", {
      blockPublicAccess: BlockPublicAccess.BLOCK_ALL,
      encryption: BucketEncryption.S3_MANAGED,
      enforceSSL: true,
      versioned: false,
      removalPolicy: RemovalPolicy.RETAIN,
      lifecycleRules: [
        { prefix: "uploads/", expiration: Duration.days(1) },
        // A stored file's upload that no commit finished (RFC 0007, "How
        // stored files go to S3"): its multipart upload goes after 7 days,
        // as its item in `uploads` does.
        {
          prefix: "files/",
          abortIncompleteMultipartUploadAfter: Duration.days(7),
        },
      ],
      // A browser uses the presigned URLs directly (NOC-245 A): PUT to
      // uploads/, GET from frames/, and for stored files PUT of each part
      // to files/, with its header x-amz-checksum-sha256, and GET from
      // files/, with Range. A CORS rule cannot name a prefix; the presigned
      // signature decides what each URL may do.
      cors: [
        {
          allowedOrigins: ["*"],
          allowedMethods: [HttpMethods.GET, HttpMethods.PUT],
          allowedHeaders: ["*"],
          maxAge: 600,
        },
      ],
    });

    this.logGroup = new LogGroup(this, "Logs", {
      retention: logRetention(props.settings),
      removalPolicy: RemovalPolicy.DESTROY,
    });

    this.api = new WebSocketApi(this, "Api", {
      apiName: `ncdb-${props.stage}-relay`,
    });
    this.stage = new WebSocketStage(this, "Stage", {
      webSocketApi: this.api,
      stageName: props.stage,
      autoDeploy: true,
    });
    this.url = this.stage.url;

    const relay = new LambdaFunction(this, "Relay", {
      runtime: Runtime.PROVIDED_AL2023,
      architecture: Architecture.ARM_64,
      memorySize: 256,
      timeout: Duration.seconds(29),
      handler: "bootstrap",
      code: Code.fromAsset(props.lambdaPackage),
      logGroup: this.logGroup,
      environment: {
        ...environment,
        NCDB_TABLE_PREFIX: prefix,
        NCDB_BUCKET: bucket.bucketName,
        NCDB_CONNECTIONS_URL: this.stage.callbackUrl,
      },
    });
    this.handler = relay;
    for (const t of tables) {
      t.grantReadWriteData(relay);
    }
    bucket.grantReadWrite(relay);
    this.api.grantManageConnections(relay);

    const integration = new WebSocketLambdaIntegration("Relay", relay);
    this.connectRoute = this.api.addRoute("$connect", { integration });
    this.api.addRoute("$disconnect", { integration });
    this.api.addRoute("$default", { integration });

    // The orphan sweep (NOC-290; RFC 0007, "How large changes go to S3"):
    // the function runs it for exactly this input
    // (ncdb_relay_lambda::invocation::SWEEP_INPUT). It runs every hour, in
    // bounded runs that continue where the last stopped, and starts a new
    // pass at most once a day (NOC-293), so a pass finishes however many
    // frames the bucket holds. A failed sweep fails the invocation, which
    // the error alarm reports.
    new Rule(this, "SweepOrphans", {
      schedule: Schedule.cron({ minute: "17" }),
      targets: [
        new LambdaTarget(relay, {
          event: RuleTargetInput.fromObject({ "ncdb-relay": "sweep-orphans" }),
          retryAttempts: 2,
        }),
      ],
    });
  }

  /// Adds the relay's alarms, and returns the topic they notify; subscribe to
  /// it to hear from them.
  addAlarms(): Topic {
    const relay = this.handler;
    const logs = this.logGroup;
    const owner = new Topic(this, "Alarms");
    const alarm = (id: string, metric: IMetric) =>
      new Alarm(this, id, {
        metric,
        threshold: 1,
        evaluationPeriods: 1,
        comparisonOperator:
          ComparisonOperator.GREATER_THAN_OR_EQUAL_TO_THRESHOLD,
        treatMissingData: TreatMissingData.NOT_BREACHING,
      }).addAlarmAction(new SnsAction(owner));
    alarm("Errors", relay.metricErrors({ period: Duration.minutes(5) }));
    alarm("Throttles", relay.metricThrottles({ period: Duration.minutes(5) }));

    // Each table's throttles and system errors (NOC-1007), with the
    // function's threshold and period: one in five minutes raises the alarm.
    // Throttles are the table's throttled reads and writes, which DynamoDB
    // counts per table; system errors it counts only per operation (NOC-1008).
    const fiveMinutes = Duration.minutes(5);
    const sum = { statistic: "Sum", period: fiveMinutes };
    for (const [name, t] of this.tables) {
      const tableName = { TableName: t.tableName };
      alarm(
        `TableThrottles-${name}`,
        sumOf(
          {
            reads: t.metric("ReadThrottleEvents", {
              ...sum,
              dimensionsMap: tableName,
            }),
            writes: t.metric("WriteThrottleEvents", {
              ...sum,
              dimensionsMap: tableName,
            }),
          },
          fiveMinutes,
        ),
      );
      const perOperation: Record<string, Metric> = {};
      for (const operation of OPERATIONS) {
        perOperation[operation.toLowerCase()] = t.metric("SystemErrors", {
          ...sum,
          dimensionsMap: { ...tableName, Operation: operation },
        });
      }
      alarm(`TableSystemErrors-${name}`, sumOf(perOperation, fiveMinutes));
    }

    // The API stage's server errors (NOC-1007). A WebSocket API counts no
    // 5XXError; ExecutionError counts the calls of the function that failed,
    // IntegrationError the function's answers other than 2xx, which the relay
    // gives only when the function itself failed.
    alarm(
      "ApiServerErrors",
      sumOf(
        {
          execution: this.stage.metric("ExecutionError", {
            statistic: "Sum",
            period: fiveMinutes,
          }),
          integration: this.stage.metric("IntegrationError", {
            statistic: "Sum",
            period: fiveMinutes,
          }),
        },
        fiveMinutes,
      ),
    );

    // A sweep logs its start before it runs and its end after; a run that
    // Lambda's timeout cut off, or that crashed, has a start without an
    // end. The alarm fires within the hour, before orphans pile up.
    const sweepPhase = (phase: string, metricName: string) =>
      new MetricFilter(this, metricName, {
        logGroup: logs,
        filterPattern: FilterPattern.all(
          FilterPattern.stringValue("$.sweep", "=", "orphans"),
          FilterPattern.stringValue("$.phase", "=", phase),
        ),
        metricNamespace: "NoCentralDb/Relay",
        metricName,
        metricValue: "1",
      }).metric({ period: Duration.hours(1), statistic: "Sum" });
    alarm(
      "SweepUnfinished",
      new MathExpression({
        expression: "FILL(started, 0) - FILL(ended, 0)",
        usingMetrics: {
          started: sweepPhase("start", "SweepStarted"),
          ended: sweepPhase("end", "SweepEnded"),
        },
        period: Duration.hours(1),
      }),
    );

    // A run that reaches the end of the frames logs its pass as completed.
    // Two days without a completed pass raise an alarm: a pass that takes
    // longer than a day, or a sweep that stopped running (NOC-293).
    const passes = new MetricFilter(this, "SweepPassCompleted", {
      logGroup: logs,
      filterPattern: FilterPattern.all(
        FilterPattern.stringValue("$.sweep", "=", "orphans"),
        FilterPattern.stringValue("$.phase", "=", "end"),
        FilterPattern.stringValue("$.pass", "=", "completed"),
      ),
      metricNamespace: "NoCentralDb/Relay",
      metricName: "SweepPassCompleted",
      metricValue: "1",
    }).metric({ period: Duration.days(1), statistic: "Sum" });
    new Alarm(this, "SweepPassOverdue", {
      metric: passes,
      threshold: 1,
      evaluationPeriods: 2,
      datapointsToAlarm: 2,
      comparisonOperator: ComparisonOperator.LESS_THAN_THRESHOLD,
      treatMissingData: TreatMissingData.BREACHING,
    }).addAlarmAction(new SnsAction(owner));
    return owner;
  }
}
