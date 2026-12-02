// Keep expression and type syntax in step with src/parser.rs.
const keywords = ['type', 'let', 'in', 'if', 'then', 'else', 'true', 'false', 'as', 'import'];
const commaList = rule => seq(rule, repeat(seq(',', rule)), optional(','));

module.exports = grammar({
  name: 'yax',
  word: $ => $.identifier,
  externals: $ => [$._compact_arrow_domain],
  reserved: { global: _ => keywords },
  extras: $ => [/[ \t\r\n\f\v]/, $.comment],

  // A later arrow distinguishes a lambda head from a method selection,
  // grouped expression, or empty attribute set.
  conflicts: $ => [
    [$._expression, $.parameter],
    [$.attribute_set, $.pattern],
  ],

  rules: {
    source_file: $ => seq(repeat(choice($.type_alias, $.interface_declaration, $.module_declaration, $.type_import)), optional($._expression)),

    module_declaration: $ => seq(optional('pub'), 'mod', field('name', $.identifier), ';'),
    type_import: $ => seq(optional('pub'), 'import', 'type', '{', commaList($.type_name), '}', 'from', $.module_path, ';'),
    module_path: $ => seq(choice('pkg', 'input'), repeat(seq('::', $.identifier))),

    type_alias: $ => seq(optional('pub'), 'type', field('name', $.identifier), '=', $._alias_type, ';'),
    interface_declaration: $ => seq(
      optional('pub'), 'interface', field('name', $.identifier),
      optional(seq('extends', $.type_name, repeat(seq(',', $.type_name)))),
      '{', repeat(choice($.interface_field, $.interface_method)), '}',
    ),
    interface_field: $ => seq(field('name', $._key), ':', $._type, ';'),
    interface_method: $ => seq(field('name', $._key), $.method_parameters, ':', $._type,
      optional(seq('=', field('body', $._expression))), ';'),
    method_definition: $ => seq(field('name', $._key), $.method_parameters,
      optional(seq(':', $._type)), '=', field('body', $._expression), ';'),
    method_parameters: $ => seq('(', 'self', repeat(seq(',', $.parameter)), optional(','), ')'),

    type_name: $ => choice($.identifier, alias($._compact_arrow_domain, $.identifier)),
    _alias_function: $ => prec.right(-1,seq($._alias_type,'->',$._alias_type)),
    _alias_type: $ => choice(alias($._alias_function,$.function_type), $.type_name, alias($._alias_list, $.list_type), alias($._alias_intersection, $.intersection_type)),
    _alias_list: $ => seq('List', '<', $._alias_type, '>'),
    _alias_intersection: $ => prec.left(seq($._alias_type, '&', $._alias_type)),
    function_type: $ => prec.right(-1,seq($._type,'->',$._type)),
    _type: $ => choice($.function_type, $.type_name, $.list_type, $.record_type, $.intersection_type),
    list_type: $ => seq('List', '<', $._type, '>'),
    record_type: $ => seq('{', optional(commaList($.type_field)), '}'),
    type_field: $ => seq(field('name', $._key), ':', $._type),
    intersection_type: $ => prec.left(seq($._type, '&', $._type)),

    _expression: $ => choice(
      $.identifier, $.integer, $.boolean, $.string, $.path, $.lookup_path,
      $.parenthesized_expression, $.list, $.attribute_set, $.constructor,
      $.lambda, $.let_expression, $.if_expression, $.import_expression,
      $.call, $.selection, $.method_access, $.cast, $.addition,
    ),
    parenthesized_expression: $ => seq('(', $._expression, ')'),
    list: $ => seq('[', optional(commaList($._expression)), ']'),
    attribute_set: $ => seq('{', repeat(choice($.attribute, $.method_definition)), '}'),
    attribute: $ => seq($.attribute_path, '=', field('value', $._expression), ';'),
    attribute_path: $ => seq($._key, repeat(seq('.', $._key))),
    constructor: $ => seq(field('type', $.identifier), $.attribute_set),
    _key: $ => choice($.string, $.identifier, alias(choice(...keywords), $.identifier)),

    lambda: $ => prec.right(-1, seq(
      choice($.parameter, $.pattern_parameter, $.parameters), '=>', field('body', $._expression),
    )),
    parameters: $ => seq('(', commaList(choice($.parameter, $.pattern_parameter)), ')'),
    parameter: $ => seq(field('name', $.identifier), optional(seq(':', $._type))),
    pattern_parameter: $ => choice(
      $.pattern,
      seq(field('alias', $.identifier), '@', $.pattern),
      seq($.pattern, '@', field('alias', $.identifier)),
    ),
    pattern: $ => seq('{', optional(choice(
      seq('...', optional(',')),
      seq($.pattern_field, repeat(seq(',', $.pattern_field)),
        optional(seq(',', optional(seq('...', optional(',')))))),
    )), '}'),
    pattern_field: $ => seq($.parameter, optional(seq('?', $._expression))),

    let_expression: $ => prec.right(-1, seq('let', repeat($.binding), 'in', field('body', $._expression))),
    binding: $ => seq(field('name', $.identifier), '=', field('value', $._expression), ';'),
    if_expression: $ => prec.right(-1, seq('if', $._expression, 'then', $._expression, 'else', $._expression)),
    import_expression: $ => seq('import', choice($.path, $.lookup_path)),
    addition: $ => prec.left(1, seq($._expression, '+', $._expression)),
    call: $ => prec.left(2, seq(field('function', $._expression), $.arguments)),
    arguments: $ => seq('(', optional(commaList($._expression)), ')'),
    selection: $ => prec.left(2, seq(field('object', $._expression), '.', field('name', $._key))),
    method_access: $ => prec.left(2, seq(field('object', $._expression), choice(':', '::'), field('name', $._key))),
    cast: $ => prec.left(2, seq($._expression, 'as', $._type)),

    identifier: _ => /[a-zA-Z_][a-zA-Z0-9_'-]*/,
    integer: _ => /-?[0-9]+/,
    boolean: _ => choice('true', 'false'),
    string: $ => choice(
      seq('"', optional($.string_content), token.immediate('"')),
      seq("''", optional(alias($._indented_content, $.string_content)), token.immediate("''")),
    ),
    string_content: $ => repeat1(choice(
      token.immediate(/[^"\\$\x00-\x1f]+|\$\$|\$/), $.escape_sequence, $.interpolation,
    )),
    _indented_content: $ => repeat1(choice(
      token.immediate(/[^'$]+|\$\$|\$|'/), alias($._indented_escape, $.escape_sequence), $.interpolation,
    )),
    interpolation: $ => seq(token.immediate('${'), $._expression, '}'),
    escape_sequence: _ => token.immediate(/\\(["\\\/$bfnrt]|u[0-9A-Fa-f]{4})/),
    _indented_escape: _ => token.immediate(/''('|\$|\\[\s\S])/),
    path: _ => /(pkg\/|\.\/|\.\.\/)[a-zA-Z0-9._+-]+(\/[a-zA-Z0-9._+-]+)*/,
    lookup_path: _ => /<[a-zA-Z0-9._+-]+(\/[a-zA-Z0-9._+-]+)*>/,
    comment: _ => token(choice(seq('#', /[^\n]*/), /\/\*[^*]*\*+([^/*][^*]*\*+)*\//)),
  },
});
