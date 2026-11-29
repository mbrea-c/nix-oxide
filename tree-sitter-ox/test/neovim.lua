-- Run against the same parser and runtime queries that Nixvim installs.
vim.opt.runtimepath:prepend(arg[1])
vim.treesitter.language.register("ox", "nix-oxide")
local buf = vim.api.nvim_create_buf(false, true)
vim.bo[buf].filetype = "nix-oxide"
local parser = assert(vim.treesitter.get_parser(buf))
assert(parser:lang() == "ox")

local function parse(lines)
  vim.api.nvim_buf_set_lines(buf, 0, -1, false, lines)
  return parser:parse()[1]:root()
end

for _, path in ipairs(vim.fn.glob(arg[2] .. "/**/*.ox", false, true)) do
  assert(not parse(vim.fn.readfile(path)):has_error(), path)
end

local lines = {
  "interface Host { port: Int; }",
  "host: Host => {",
  "  port = host:portAt(2);",
  "  f = host::portAt;",
  "  path = <kiln/host>;",
  "}",
}
assert(not parse(lines):has_error())
vim.treesitter.start(buf)
local function capture(row, text, expected)
  local column = assert(lines[row]:find(text, 1, true)) - 1
  for _, hit in ipairs(vim.treesitter.get_captures_at_pos(buf, row - 1, column)) do
    if hit.capture == expected then return end
  end
  error(("expected @%s on %s"):format(expected, text))
end
capture(1, "Host", "type.definition")
capture(1, "port", "property")
capture(1, "Int", "type.builtin")
capture(2, "host", "variable.parameter")
capture(3, "portAt", "function.method.call")
capture(4, "::", "operator")
capture(5, "<kiln/host>", "string.special.path")
local folds = assert(vim.treesitter.query.get("ox", "folds"))
assert(folds:iter_captures(parser:parse()[1]:root(), buf)())
assert(parse({ "{ port = ; }" }):has_error())
assert(not parse({ "{ port = 22; }" }):has_error())
