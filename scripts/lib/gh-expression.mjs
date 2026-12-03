// A GitHub Actions expression evaluator for the workflow contract tests
// (NOC-782); scripts/gh-expression.test.mjs states what it covers. It reads
// the subset the workflows use: literals, property access (`a.b`, `a['b']`,
// `a.*.b`), `!`, `==`, `!=`, `&&`, `||`, parentheses, contains() and the
// status functions. Anything else throws, so a workflow that starts to use
// it fails its contract test instead of being evaluated wrongly.

const TOKEN =
  /\s*(?:(\d+(?:\.\d+)?)|'((?:[^']|'')*)'|([A-Za-z_][A-Za-z0-9_-]*)|(==|!=|&&|\|\||[!().,[\]*]))/y;

function tokenize(source) {
  const tokens = [];
  TOKEN.lastIndex = 0;
  let rest = source.trim();
  while (rest.length > 0) {
    TOKEN.lastIndex = 0;
    const match = TOKEN.exec(rest);
    if (!match) throw new SyntaxError(`unexpected input: ${rest}`);
    const [all, number, string, name, op] = match;
    if (number !== undefined) tokens.push({ kind: "value", value: +number });
    else if (string !== undefined)
      tokens.push({ kind: "value", value: string.replaceAll("''", "'") });
    else if (name !== undefined) tokens.push({ kind: "name", value: name });
    else tokens.push({ kind: "op", value: op });
    rest = rest.slice(all.length).trimStart();
  }
  return tokens;
}

/** GitHub's truthiness: false, 0, -0, "", null and NaN are falsy. */
export function truthy(value) {
  if (value === null || value === undefined) return false;
  if (typeof value === "number") return value !== 0 && !Number.isNaN(value);
  if (typeof value === "string") return value !== "";
  if (typeof value === "boolean") return value;
  return true;
}

const toNumber = (value) => {
  if (value === null || value === undefined) return 0;
  if (typeof value === "boolean") return value ? 1 : 0;
  if (typeof value === "number") return value;
  if (typeof value === "string") return value.trim() === "" ? 0 : Number(value);
  return Number.NaN;
};

function equals(a, b) {
  const left = a ?? null;
  const right = b ?? null;
  if (typeof left === "string" && typeof right === "string")
    return left.toLowerCase() === right.toLowerCase();
  if (typeof left === typeof right && typeof left === "object")
    return left === right;
  if (typeof left === typeof right) return left === right;
  if (typeof left === "object" && left !== null) return false;
  if (typeof right === "object" && right !== null) return false;
  return toNumber(left) === toNumber(right);
}

function contains(haystack, needle) {
  if (Array.isArray(haystack)) return haystack.some((x) => equals(x, needle));
  return String(haystack ?? "")
    .toLowerCase()
    .includes(String(needle ?? "").toLowerCase());
}

const child = (value, key) => {
  if (Array.isArray(value) && key !== "*") return null;
  if (value === null || typeof value !== "object") return null;
  return value[key] ?? null;
};

/**
 * Evaluates `source` (with or without `${{ }}`) against `context`.
 * `status` is what success(), failure() and cancelled() read: the outcome
 * of the job's needs, or of the steps before this one.
 */
export function evaluate(source, context, { status = "success" } = {}) {
  const inner = source.trim().replace(/^\$\{\{([\s\S]*)\}\}$/, "$1");
  const tokens = tokenize(inner);
  let at = 0;
  const peek = () => tokens[at];
  const isOp = (op) => peek()?.kind === "op" && peek().value === op;
  const expect = (op) => {
    if (!isOp(op)) throw new SyntaxError(`expected ${op} at token ${at}`);
    at += 1;
  };

  const functions = {
    contains: (args) => contains(args[0], args[1]),
    always: () => true,
    success: () => status === "success",
    failure: () => status === "failure",
    cancelled: () => status === "cancelled",
  };

  function primary() {
    const token = peek();
    if (!token) throw new SyntaxError("unexpected end of expression");
    at += 1;
    if (token.kind === "value") return token.value;
    if (token.kind === "op" && token.value === "(") {
      const value = or();
      expect(")");
      return value;
    }
    if (token.kind === "op" && token.value === "!") return !truthy(primary());
    if (token.kind !== "name")
      throw new SyntaxError(`unexpected ${token.value}`);
    if (token.value === "true") return true;
    if (token.value === "false") return false;
    if (token.value === "null") return null;
    if (isOp("(")) {
      const fn = functions[token.value];
      if (!fn) throw new SyntaxError(`unsupported function ${token.value}`);
      at += 1;
      const args = [];
      while (!isOp(")")) {
        if (args.length > 0) expect(",");
        args.push(or());
      }
      expect(")");
      return fn(args);
    }
    return access(context[token.value] ?? null);
  }

  function access(start) {
    let value = start;
    let mapped = false;
    const step = (key) => {
      if (mapped) return value.map((item) => child(item, key));
      return child(value, key);
    };
    for (;;) {
      if (isOp(".")) {
        at += 1;
        const token = peek();
        at += 1;
        if (token?.kind === "op" && token.value === "*") {
          value = Array.isArray(value) ? value : Object.values(value ?? {});
          mapped = true;
        } else if (token?.kind === "name") value = step(token.value);
        else throw new SyntaxError(`unexpected ${token?.value} after .`);
      } else if (isOp("[")) {
        at += 1;
        const key = or();
        expect("]");
        value = step(key);
      } else return value;
    }
  }

  function comparison() {
    const left = primary();
    if (isOp("==") || isOp("!=")) {
      const op = peek().value;
      at += 1;
      const same = equals(left, primary());
      return op === "==" ? same : !same;
    }
    return left;
  }

  function and() {
    let value = comparison();
    while (isOp("&&")) {
      at += 1;
      const right = comparison();
      value = truthy(value) ? right : value;
    }
    return value;
  }

  function or() {
    let value = and();
    while (isOp("||")) {
      at += 1;
      const right = and();
      value = truthy(value) ? value : right;
    }
    return value;
  }

  const value = or();
  if (at !== tokens.length)
    throw new SyntaxError(`unexpected ${tokens[at].value}`);
  return value;
}
