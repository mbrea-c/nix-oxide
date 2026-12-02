#include "tree_sitter/parser.h"

// In a type, the '-' in T->U starts the arrow. Elsewhere it can end a
// perfectly valid identifier. Mark the token end before inspecting '>'.
void *tree_sitter_yax_external_scanner_create(void) { return NULL; }
void tree_sitter_yax_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_yax_external_scanner_serialize(void *payload, char *buffer) {
  (void)payload; (void)buffer; return 0;
}
void tree_sitter_yax_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
  (void)payload; (void)buffer; (void)length;
}

static bool letter(int32_t c) {
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';
}

bool tree_sitter_yax_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid) {
  (void)payload;
  if (!valid[0]) return false;
  while (lexer->lookahead == ' ' || (lexer->lookahead >= '\t' && lexer->lookahead <= '\r'))
    lexer->advance(lexer, true);
  if (!letter(lexer->lookahead)) return false;
  for (;;) {
    int32_t c = lexer->lookahead;
    if (c == '-') {
      lexer->mark_end(lexer);
      lexer->advance(lexer, false);
      if (lexer->lookahead == '>') {
        lexer->result_symbol = 0;
        return true;
      }
    } else if (letter(c) || (c >= '0' && c <= '9') || c == '\'') {
      lexer->advance(lexer, false);
    } else {
      return false;
    }
  }
}
