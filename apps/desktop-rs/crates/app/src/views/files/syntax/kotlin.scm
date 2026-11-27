(identifier) @variable

(line_comment) @comment
(block_comment) @comment
(shebang) @comment

(string_literal) @string
(multiline_string_literal) @string
(character_literal) @string
(escape_sequence) @string.escape
(interpolation ["${" "}"] @punctuation.special)

(number_literal) @number
(float_literal) @number

(annotation) @attribute
(label) @label

(function_declaration name: (identifier) @function)
(call_expression (identifier) @function)
(call_expression (navigation_expression (identifier) @function .))

(class_declaration name: (identifier) @type)
(object_declaration name: (identifier) @type)
(user_type (identifier) @type)
(type_alias (identifier) @type)

(parameter (identifier) @variable.parameter)
(this_expression) @variable.builtin
(super_expression) @variable.builtin

(package_header (qualified_identifier) @module)
(import (qualified_identifier) @module)

[
  "abstract" "actual" "annotation" "as" "by" "catch" "class" "companion" "const"
  "constructor" "crossinline" "data" "do" "else" "enum" "expect" "external" "final"
  "finally" "for" "fun" "get" "if" "import" "in" "infix" "init" "inline" "inner"
  "interface" "internal" "is" "lateinit" "noinline" "object" "open" "operator" "out"
  "override" "package" "private" "protected" "public" "return" "sealed" "set"
  "suspend" "tailrec" "throw" "try" "typealias" "val" "value" "var" "vararg" "when"
  "where" "while"
] @keyword

[ "(" ")" "[" "]" "{" "}" ] @punctuation.bracket
[ "." "," ";" ":" "::" ] @punctuation.delimiter
