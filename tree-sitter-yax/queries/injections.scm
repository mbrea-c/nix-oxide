; Capture a single string body so Neovim excludes its interpolation expressions.
; Each string forms its own embedded document, even when two settings use Lua.

((comment) @injection.content (#set! injection.language "comment"))

((comment) @injection.language
  . (string (string_content) @injection.content)
  (#lua-match? @injection.language "^#%s*[%w_+-]+%s*$")
  (#gsub! @injection.language "^#%s*([%w_+-]+)%s*$" "%1"))

((comment) @injection.language
  . (string (string_content) @injection.content)
  (#lua-match? @injection.language "^/%*%s*[%w_+-]+%s*%*/$")
  (#gsub! @injection.language "^/%*%s*([%w_+-]+)%s*%*/$" "%1"))

((attribute (attribute_path [(identifier) @_key (string (string_content) @_key)] .)
  value: [
    (string (string_content) @injection.content)
    (list (string (string_content) @injection.content))
    (let_expression body: (string (string_content) @injection.content))
    (call (arguments (string (string_content) @injection.content) .))
    (call (arguments (call (arguments (string (string_content) @injection.content) .)) .))
    (call (arguments (call (arguments (call (arguments (string (string_content) @injection.content) .)) .)) .))
    (call (arguments (list (string (string_content) @injection.content))))
    (call (arguments (list (call (arguments (string (string_content) @injection.content) .)))))
  ])
  (#any-of? @_key "__raw" "extraConfigLua" "extraConfigLuaPre" "extraConfigLuaPost")
  (#set! injection.language "lua"))

((attribute (attribute_path [(identifier) @_key (string (string_content) @_key)] .)
  value: [
    (string (string_content) @injection.content)
    (list (string (string_content) @injection.content))
    (let_expression body: (string (string_content) @injection.content))
    (call (arguments (string (string_content) @injection.content) .))
    (call (arguments (call (arguments (string (string_content) @injection.content) .)) .))
    (call (arguments (call (arguments (call (arguments (string (string_content) @injection.content) .)) .)) .))
    (call (arguments (list (string (string_content) @injection.content))))
    (call (arguments (list (call (arguments (string (string_content) @injection.content) .)))))
  ])
  (#any-of? @_key "extraConfigVim" "extraConfigVimPre" "extraConfigVimPost")
  (#set! injection.language "vim"))

((attribute (attribute_path [(identifier) @_ns (string (string_content) @_ns)] [(identifier) @_key (string (string_content) @_key)] .)
  value: [
    (string (string_content) @injection.content)
    (list (string (string_content) @injection.content))
    (let_expression body: (string (string_content) @injection.content))
    (call (arguments (string (string_content) @injection.content) .))
    (call (arguments (call (arguments (string (string_content) @injection.content) .)) .))
    (call (arguments (call (arguments (call (arguments (string (string_content) @injection.content) .)) .)) .))
    (call (arguments (list (string (string_content) @injection.content))))
    (call (arguments (list (call (arguments (string (string_content) @injection.content) .)))))
  ])
  (#eq? @_ns "luaConfig")
  (#any-of? @_key "pre" "post" "content")
  (#set! injection.language "lua"))

((attribute (attribute_path [(identifier) @_ns (string (string_content) @_ns)] .)
  value: (attribute_set (attribute (attribute_path [(identifier) @_key (string (string_content) @_key)] .) value: [
    (string (string_content) @injection.content)
    (list (string (string_content) @injection.content))
    (let_expression body: (string (string_content) @injection.content))
    (call (arguments (string (string_content) @injection.content) .))
    (call (arguments (call (arguments (string (string_content) @injection.content) .)) .))
    (call (arguments (call (arguments (call (arguments (string (string_content) @injection.content) .)) .)) .))
    (call (arguments (list (string (string_content) @injection.content))))
    (call (arguments (list (call (arguments (string (string_content) @injection.content) .)))))
  ])))
  (#eq? @_ns "luaConfig")
  (#any-of? @_key "pre" "post" "content")
  (#set! injection.language "lua"))

((attribute (attribute_path [(identifier) @_key (string (string_content) @_key)] .) value: (string (string_content) @injection.content))
  (#match? @_key "^(script|[A-Za-z]+Phase|(pre|post)[A-Za-z]+)$")
  (#set! injection.language "bash"))

((call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
  (arguments (attribute_set (attribute (attribute_path [(identifier) @_key (string (string_content) @_key)] .) value: (string (string_content) @injection.content)))))
  (#eq? @_fn "writeShellApplication")
  (#eq? @_key "text")
  (#set! injection.language "bash"))

((call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
  (arguments . (string (string_content) @injection.content)))
  (#match? @_fn "^mkRaw$")
  (#set! injection.language "lua"))

((call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
  (arguments . (string (string_content) @injection.content)))
  (#match? @_fn "^match$")
  (#set! injection.language "regex"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (_) (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^(runCommand|write(Bash|Dash|ShellScript))[A-Za-z]*$")
  (#set! injection.language "bash"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (_) (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^writeFish[A-Za-z]*$")
  (#set! injection.language "fish"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (_) (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^writeHaskell[A-Za-z]*$")
  (#set! injection.language "haskell"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (_) (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^writeJS[A-Za-z]*$")
  (#set! injection.language "javascript"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (_) (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^writePerl[A-Za-z]*$")
  (#set! injection.language "perl"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (_) (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^writePy[A-Za-z0-9]*$")
  (#set! injection.language "python"))

([
  (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
    (arguments (string (string_content) @injection.content) .))
  (call function: [(call function: [(identifier) @_fn (selection name: (identifier) @_fn)])
                   (call function: (call function: [(identifier) @_fn (selection name: (identifier) @_fn)]))]
    (arguments (string (string_content) @injection.content) .))
]
  (#match? @_fn "^writeRust[A-Za-z]*$")
  (#set! injection.language "rust"))

((call function: [(identifier) @_fn (selection name: (identifier) @_fn)]
  (arguments (attribute_set (attribute (attribute_path [(identifier) @_key (string (string_content) @_key)] .) value: (string (string_content) @injection.content)))))
  (#any-of? @_fn "runTest" "nixosTest")
  (#eq? @_key "testScript")
  (#set! injection.language "python"))

((attribute_set (attribute (attribute_path [(identifier) @_type (string (string_content) @_type)] .) value: (string (string_content) @_lang))
  (attribute (attribute_path [(identifier) @_cfg (string (string_content) @_cfg)] .) value: (string (string_content) @injection.content)))
  (#eq? @_type "type") (#eq? @_lang "lua") (#eq? @_cfg "config")
  (#set! injection.language "lua"))

((attribute_set (attribute (attribute_path [(identifier) @_cfg (string (string_content) @_cfg)] .) value: (string (string_content) @injection.content))
  (attribute (attribute_path [(identifier) @_type (string (string_content) @_type)] .) value: (string (string_content) @_lang)))
  (#eq? @_type "type") (#eq? @_lang "lua") (#eq? @_cfg "config")
  (#set! injection.language "lua"))
