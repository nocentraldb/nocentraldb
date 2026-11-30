// Invitations and members (RFC 0009, "Invitations and members"; NOC-176
// slice 4b). A member's invitation is its text and, for this member's own,
// its account's fingerprint; `nc.invitation(text)` reads one back. A
// space's members are added by invitation, listed, re-roled and removed by
// their id, 64 lowercase hex digits (NOC-298). The shapes RFC 0009 leaves
// open follow NOC-305 A and A (Carsten, 2026-11-13). Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { NcError } from "../src/error.ts";
import { type Invitation, nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const SPACE = "0123456789abcdef0123456789abcdef";
const MEMBER = "ab".repeat(32);
const TEXT = "ncdb-invite-1:AQIDBA";
const FINGERPRINT =
  "12345 67890 12345 67890 12345 67890 12345 67890 12345 67890 12345 67890";
/** The fingerprint of the account FINGERPRINT's account is linked into. */
const LINKED =
  "09876 54321 09876 54321 09876 54321 09876 54321 09876 54321 09876 54321";
const ADDED = {
  code: "memberAdded",
  text: "The new member reads the whole history of this space.",
};

type Call = { call: string; args: Record<string, unknown> };

/** A fake core that answers the membership calls, `members.add` with `add`, and `members.list` with `listed` when given. */
const fake = (
  add: (args: Record<string, unknown>) => Record<string, unknown> = () => ({
    ok: { notice: ADDED },
  }),
  listed?: readonly Record<string, unknown>[],
) => {
  const calls: Call[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as Call & { id: number };
      calls.push({ call, args });
      const ok = (value: unknown) => encode({ id, ok: value });
      switch (call) {
        case "invitation":
          return ok({ text: TEXT, fingerprint: FINGERPRINT, member: MEMBER });
        case "spaces.create":
          return ok(SPACE);
        case "members.add":
          return encode({ id, ...add(args) });
        case "members.list":
          if (listed !== undefined) return ok(listed);
          return ok([
            {
              id: MEMBER,
              account: FINGERPRINT,
              linkedTo: LINKED,
              kind: "device",
              role: "admin",
              self: true,
            },
          ]);
        case "members.remove":
          return ok({ notice: { code: "memberRemoved", text: "kept" } });
        case "members.setRole":
          return ok({ notice: { code: "roleSet", text: "kept" } });
        default:
          return ok(null);
      }
    },
    terminate: () => {},
    listen: () => {},
  };
  return { core, calls };
};

test("db.invitation() gives this member's invitation: its text and its account's fingerprint", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const invitation = await db.invitation();
  expect(invitation.toString()).toBe(TEXT);
  expect(String(invitation)).toBe(TEXT);
  expect(invitation.fingerprint).toBe(FINGERPRINT);
});

test("db.member and db.invitation().member give this member's id before any space holds it (NOC-661 C)", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  expect(calls.some((c) => c.call.startsWith("members."))).toBe(false);
  expect(db.member).toBe(MEMBER);
  expect((await db.invitation()).member).toBe(MEMBER);
  // The id an admin's list shows for it.
  const project = await db.spaces.create();
  const [listed] = await project.members.list();
  expect(listed?.id).toBe(db.member);
  expectTypeOf(db.member).toEqualTypeOf<string>();
  expectTypeOf<Invitation["member"]>().toEqualTypeOf<string | undefined>();
});

test("nc.invitation(text) reads an invitation's text back, without its fingerprint or member id", () => {
  const invitation = nc.invitation(` ${TEXT}\n`);
  expect(invitation.toString()).toBe(TEXT);
  expect(invitation.fingerprint).toBeUndefined();
  expect(invitation.member).toBeUndefined();
});

test("nc.invitation refuses a text that is not an invitation with invalidValue", () => {
  for (const text of [
    "",
    "hello",
    "ncdb-invite-1:",
    "ncdb-invite-1:a+b/",
    "ncdb-invite-2:AQID",
  ]) {
    let thrown: unknown;
    try {
      nc.invitation(text);
    } catch (error) {
      thrown = error;
    }
    expect(thrown, text).toBeInstanceOf(NcError);
    expect((thrown as NcError).code, text).toBe("invalidValue");
  }
});

test("members.add sends the space, the invitations' texts, the role and the fingerprint, and gives the notice", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const added = await project.members.add(nc.invitation(TEXT), {
    role: "writer",
    fingerprint: FINGERPRINT,
  });
  expect(added.notice).toEqual(ADDED);
  expect(calls.at(-1)).toEqual({
    call: "members.add",
    args: {
      space: SPACE,
      invitations: [TEXT],
      role: "writer",
      fingerprint: FINGERPRINT,
    },
  });
  await project.members.add([nc.invitation(TEXT), await db.invitation()]);
  expect(calls.at(-1)?.args).toEqual({
    space: SPACE,
    invitations: [TEXT, TEXT],
  });
});

test("an account new to this device fails with unknownAccount, carrying the fingerprint to compare", async () => {
  const { core } = fake(() => ({
    error: {
      code: "unknownAccount",
      message: "compare the fingerprint",
      fingerprint: FINGERPRINT,
    },
  }));
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const refused = await project.members
    .add(nc.invitation(TEXT), { role: "writer" })
    .catch((error: unknown) => error);
  expect(refused).toBeInstanceOf(NcError);
  expect((refused as NcError).code).toBe("unknownAccount");
  expect((refused as NcError).fingerprint).toBe(FINGERPRINT);
});

test("members.list gives each member's id, account, the account it is linked into, kind, role and whether it is this member", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const [listed] = await project.members.list();
  // The owner's NOC-307 A1: the account the old fingerprint is linked into.
  const linkedTo: string | null | undefined = listed?.linkedTo;
  expect(linkedTo).toBe(LINKED);
  expect(await project.members.list()).toEqual([
    {
      id: MEMBER,
      account: FINGERPRINT,
      linkedTo: LINKED,
      kind: "device",
      role: "admin",
      self: true,
    },
  ]);
});

test("members.setRole and members.remove name a member by its id, and give their notice", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const lowered = await project.members.setRole(MEMBER, "reader");
  expect(lowered.notice.code).toBe("roleSet");
  expect(calls.at(-1)).toEqual({
    call: "members.setRole",
    args: { space: SPACE, member: MEMBER, role: "reader" },
  });
  const removed = await project.members.remove(MEMBER);
  expect(removed.notice.code).toBe("memberRemoved");
  expect(calls.at(-1)).toEqual({
    call: "members.remove",
    args: { space: SPACE, member: MEMBER },
  });
});

test("their types are RFC 0009's", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const [member] = await project.members.list();
  expectTypeOf(member?.role).toEqualTypeOf<
    "reader" | "writer" | "admin" | null | undefined
  >();
  expectTypeOf(member?.kind).toEqualTypeOf<
    "device" | "agent" | "subAgent" | undefined
  >();
  expectTypeOf(project.members.setRole)
    .parameter(1)
    .toEqualTypeOf<"reader" | "writer" | "admin">();
  const added = await project.members.add(nc.invitation(TEXT), {
    role: "admin",
  });
  expectTypeOf(added.notice.code).toEqualTypeOf<string>();
});

test("members.list gives a sub-agent's parent, the id of the agent that signed its certificate, and no parent for devices and agents (NOC-684 A)", async () => {
  const AGENT = "cd".repeat(32);
  const SUB_AGENT = "ef".repeat(32);
  const member = (id: string, kind: string, parent?: string) => ({
    id,
    account: FINGERPRINT,
    linkedTo: null,
    kind,
    role: "writer",
    self: false,
    ...(parent === undefined ? {} : { parent }),
  });
  const { core } = fake(undefined, [
    member(MEMBER, "device"),
    member(AGENT, "agent"),
    member(SUB_AGENT, "subAgent", AGENT),
  ]);
  const db = await connect(core, { model, lock });
  const project = await db.spaces.create();
  const [device, agent, subAgent] = await project.members.list();
  expectTypeOf(subAgent?.parent).toEqualTypeOf<string | undefined>();
  expect(subAgent?.parent).toBe(AGENT);
  expect(device).not.toHaveProperty("parent");
  expect(agent).not.toHaveProperty("parent");
});
