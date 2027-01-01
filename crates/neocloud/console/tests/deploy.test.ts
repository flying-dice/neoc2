// Run with `bun test tests/deploy.test.ts`. It is outside `src`, because `bun run check` has no types for `bun:test`.
import { describe, expect, test } from "bun:test";
import { EXAMPLE, packSource, readPackage, requestedApis } from "../src/lib/neoc2/deploy";

const HTTP = "@neocloud/http";
const KV = "@neocloud/kv";

describe("finds the module that is required", () => {
  const sources: [string, string][] = [
    ["double quotes", 'require("@neocloud/http")'],
    ["single quotes", "require('@neocloud/http')"],
    ["backticks", "require(`@neocloud/http`)"],
    ["a long bracket", "require([[@neocloud/http]])"],
    ["a long bracket with =", "require([=[@neocloud/http]=])"],
    ["a long bracket with several =", "require([===[@neocloud/http]===])"],
    ["a long bracket that starts with a line break", "require([[\n@neocloud/http]])"],
    ["a long bracket that starts with a Windows line break", "require([[\r\n@neocloud/http]])"],
    ["no parentheses, short", 'require "@neocloud/http"'],
    ["no parentheses, long", "require[[@neocloud/http]]"],
    ["more parentheses", "require(([[@neocloud/http]]))"],
    ["space and line breaks", "require \n\t( \r\n [[@neocloud/http]] )"],
    ["comments between", "require --[[ a ]] ( --[==[ ]] \n b ]==] -- c\n [[@neocloud/http]] --[[ d ]] )"],
    ["a call on the result", "require([[@neocloud/http]]).on_request(f)"],
    ["an escaped character", 'require("@neocloud\\/http")'],
    ["a decimal escape", 'require("\\64neocloud/http")'],
    ["a hexadecimal escape", 'require("\\x40neocloud/http")'],
    ["a Unicode escape", 'require("\\u{0040}neocloud/http")'],
    ["a Unicode escape in backticks", "require(`\\u{40}neocloud/http`)"],
    ["a \\z escape", 'require("@neocloud/\\z\n    http")'],
    ["an expression in backticks", 'print(`{ { a = require("@neocloud/http") }.a } "`)'],
    ["after a comment that Windows ends", "-- a\r\nrequire([[@neocloud/http]])"],
    ["after a text with an escaped quote", 'print("\\"") require([[@neocloud/http]])'],
    ["after a text with a comment", 'print("--[[") require([[@neocloud/http]])'],
    ["after backticks with a comment", "print(`--[[ {a} --`) require([[@neocloud/http]])"],
    ["after a text that is not closed", 'print("\nrequire([[@neocloud/http]])'],
    ["after an index", "a[b[1]] = require([[@neocloud/http]])"],
    ["joined to a text before it", 'print("a" .. require("@neocloud/http").name)'],
    ["joined to a text before it, without space", "print(a..require[[@neocloud/http]].name)"],
    ["joined to a text after it", 'print(require("@neocloud/http") .. "a")'],
    ["no parentheses, joined to a text after it", 'print(require "@neocloud/http" .. "a")'],
    ["a type after the name", 'require("@neocloud/http" :: any)'],
    ["after a comment that ends with a dot", "local a = b -- c.\nrequire([[@neocloud/http]])"],
    ["beside a method of that name", 'a:require("@neocloud/kv") require("@neocloud/http")'],
  ];
  for (const [what, source] of sources) test(what, () => expect(requestedApis(source)).toEqual([HTTP]));
});

describe("finds nothing in", () => {
  const sources: [string, string][] = [
    ["a comment", "-- require([[@neocloud/http]])"],
    ["a long comment", "--[[\nrequire('@neocloud/http')\n]]"],
    ["a long comment with =", "--[=[ ]] require([[@neocloud/http]]) ]=]"],
    ["a long comment that is not closed", "--[[ require('@neocloud/http')"],
    ["a text", "print('require(\"@neocloud/http\")')"],
    ["a text that goes on after \\z", "print('\\z\n require(\"@neocloud/http\")')"],
    ["a text that goes on after a line break", 'print("\\\r\n require([[@neocloud/http]])")'],
    ["a long text", "print([=[ require([[@neocloud/http]]) ]=])"],
    ["backticks", "print(`require('@neocloud/http')`)"],
    ["backticks after an expression", "print(`{a} require('@neocloud/http')`)"],
    ["brackets that do not match", "require([=[@neocloud/http]])"],
    ["a long bracket that is not closed", "require([[@neocloud/http"],
    ["a text that is not closed", 'require("@neocloud/http\n")'],
    ["an escape in a long bracket", "require([[\\64neocloud/http]])"],
    ["a name with space around it", "require([[ @neocloud/http ]])"],
    ["a name with a second line break", "require([[\n\n@neocloud/http]])"],
    ["a name that ends with a line break", "require([[@neocloud/http\n]])"],
    ["a name with a control character", 'require("@neocloud/\\http\\n")'],
    ["a name that is put together", 'require("@neocloud/" .. name)'],
    ["an expression as the name", "require(`@neocloud/{name}`)"],
    ["a module of another package", "require([[@lute/fs]]) require('./http')"],
    ["another function", "required([[@neocloud/http]]) my_require([[@neocloud/http]])"],
    ["another argument", "require(a, [[@neocloud/http]])"],
    ["a function in a table", 'object.require("@neocloud/http")'],
    ["a function in a table, long", "object.require[[@neocloud/http]]"],
    ["a method", 'object:require("@neocloud/http")'],
    ["a method, long", "object:require[[@neocloud/http]]"],
    ["a function in a table, with comments", 'object. --[[ a ]] require --[[ b ]] ("@neocloud/http")'],
    ["a method, with comments", "object: -- a\n require --[=[ b ]=] [[@neocloud/http]]"],
    ["a method of a result", 'a().b:require("@neocloud/http")'],
    ["a name with more joined to it", 'require("@neocloud/http" .. name)'],
    ["a long name with more joined to it, with comments", "require([[@neocloud/http]] --[[ a ]] .. name)"],
    ["a field", "local a = { require = [[@neocloud/http]] }"],
    ["an empty source", ""],
  ];
  for (const [what, source] of sources) test(what, () => expect(requestedApis(source)).toEqual([]));
});

test("lists each module once, in order", () => {
  expect(requestedApis("require([[@neocloud/kv]]) require('@neocloud/http') require([=[@neocloud/kv]=])")).toEqual([HTTP, KV]);
});

test("keeps a module that it does not know, so that the server can refuse it", () => {
  expect(requestedApis("require([[@neocloud/not-there]])")).toEqual(["@neocloud/not-there"]);
});

test("reads the example", () => expect(requestedApis(EXAMPLE)).toEqual([HTTP]));

describe("finds nothing in a long input of", () => {
  const many = 300_000;
  const starts = ["[", "[=", "[[", "]=", "--[", "--[=", '"\\z  ', "'\\", "`{", "{", "require(", "require --[[]]", "\\u{0", "=", " "];
  for (const start of starts) {
    test(JSON.stringify(start), () => expect(requestedApis(start.repeat(many))).toEqual([]));
    test(`${JSON.stringify(start)} in a name`, () => expect(requestedApis(`require("${start.repeat(many)}`)).toEqual([]));
  }
});

test("the archive has the source and requests what the preview shows", async () => {
  const source = "local http = require([==[@neocloud/http]==])\nlocal kv = require --[[ kept ]] [[@neocloud/kv]]\n";
  const { preview } = await readPackage(new File([await packSource("shop", source)], "shop.tar.gz"));
  expect(preview).toEqual({ complete: true, files: 2, hasMain: true, manifest: { app: "shop", version: undefined, requests: requestedApis(source) } });
  expect(preview.manifest?.requests).toEqual([HTTP, KV]);
});
