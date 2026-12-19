/**
 * Einfache Syntaxhervorhebung für Code-Listings (ohne fremde Bibliothek): zerlegt Quelltext in Kommentare,
 * Zeichenketten, Zahlen, Schlüsselwörter, Typen und Sonstiges. Reine Anzeige im Editor – der LaTeX-Export
 * (`lstlisting`) bleibt unverändert und hebt im PDF selbst hervor.
 */

export type TokenKind = "comment" | "string" | "number" | "keyword" | "type" | "meta" | "variable" | "tag" | "attribute";
export type Token = { from: number; to: number; kind: TokenKind };

type Language = {
  lineComments: string[];
  blockComments?: Array<[string, string]>;
  /** Anführungszeichen; `"""`/`'''` (Python) vor den einfachen angeben */
  strings: string[];
  keywords: string[];
  types?: string[];
  ignoreCase?: boolean;
  /** `#include`-artige Zeilen (Präprozessor) */
  preprocessor?: boolean;
  /** `$name` / `${name}` */
  shellVariables?: boolean;
  /** `\befehl` */
  texCommands?: boolean;
  /** Tags `<name attr="…">` */
  markup?: boolean;
};

const C_TYPES = ["int", "long", "short", "char", "float", "double", "void", "bool", "unsigned", "signed", "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t", "int64_t", "auto", "string"];
const C_KEYWORDS = ["if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "return", "goto", "struct", "union", "enum", "typedef", "static", "const", "extern", "volatile", "register", "inline", "sizeof", "true", "false", "NULL", "nullptr"];

const LANGUAGES: Record<string, Language> = {
  python: {
    lineComments: ["#"],
    strings: ['"""', "'''", '"', "'"],
    keywords: ["and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "None", "True", "False", "match", "case"],
    types: ["int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object", "self", "cls"],
  },
  c: { lineComments: ["//"], blockComments: [["/*", "*/"]], strings: ['"', "'"], keywords: C_KEYWORDS, types: C_TYPES, preprocessor: true },
  "c++": {
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: ['"', "'"],
    keywords: [...C_KEYWORDS, "class", "public", "private", "protected", "virtual", "override", "template", "typename", "namespace", "using", "new", "delete", "try", "catch", "throw", "this", "operator", "constexpr", "noexcept", "final", "explicit", "friend"],
    types: [...C_TYPES, "vector", "map", "set", "std", "wchar_t"],
    preprocessor: true,
  },
  java: {
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: ['"', "'"],
    keywords: ["abstract", "assert", "break", "case", "catch", "class", "continue", "default", "do", "else", "enum", "extends", "final", "finally", "for", "if", "implements", "import", "instanceof", "interface", "native", "new", "package", "private", "protected", "public", "return", "static", "super", "switch", "synchronized", "this", "throw", "throws", "try", "volatile", "while", "true", "false", "null", "var", "record"],
    types: ["int", "long", "short", "byte", "char", "float", "double", "boolean", "void", "String", "Integer", "List", "Map", "Object"],
  },
  javascript: {
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: ["`", '"', "'"],
    keywords: ["async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends", "finally", "for", "function", "if", "import", "in", "instanceof", "let", "new", "of", "return", "static", "super", "switch", "this", "throw", "try", "typeof", "var", "void", "while", "with", "yield", "true", "false", "null", "undefined"],
    types: ["Array", "Object", "String", "Number", "Boolean", "Promise", "Map", "Set"],
  },
  bash: {
    lineComments: ["#"],
    strings: ['"', "'"],
    keywords: ["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "exit", "local", "export", "break", "continue", "select", "echo", "cd", "source", "alias", "unset", "read", "set"],
    shellVariables: true,
  },
  sql: {
    lineComments: ["--"],
    blockComments: [["/*", "*/"]],
    strings: ["'"],
    keywords: ["select", "from", "where", "and", "or", "not", "in", "is", "null", "as", "join", "inner", "left", "right", "outer", "full", "on", "group", "by", "order", "having", "limit", "offset", "insert", "into", "values", "update", "set", "delete", "create", "table", "alter", "drop", "index", "view", "primary", "key", "foreign", "references", "distinct", "union", "all", "like", "between", "exists", "case", "when", "then", "else", "end", "asc", "desc", "count", "sum", "avg", "min", "max"],
    types: ["int", "integer", "varchar", "char", "text", "date", "timestamp", "boolean", "float", "double", "decimal", "numeric", "serial"],
    ignoreCase: true,
  },
  matlab: {
    lineComments: ["%"],
    blockComments: [["%{", "%}"]],
    strings: ['"', "'"],
    keywords: ["break", "case", "catch", "classdef", "continue", "else", "elseif", "end", "for", "function", "global", "if", "otherwise", "parfor", "persistent", "return", "switch", "try", "while", "true", "false"],
    types: ["zeros", "ones", "eye", "size", "length", "disp", "plot", "figure", "sin", "cos", "sqrt", "numel"],
  },
  r: {
    lineComments: ["#"],
    strings: ['"', "'"],
    keywords: ["if", "else", "repeat", "while", "for", "in", "function", "return", "break", "next", "TRUE", "FALSE", "NULL", "NA", "Inf", "NaN"],
    types: ["c", "list", "data.frame", "matrix", "vector", "library", "print", "paste"],
  },
  html: { lineComments: [], blockComments: [["<!--", "-->"]], strings: [], keywords: [], markup: true },
  xml: { lineComments: [], blockComments: [["<!--", "-->"]], strings: [], keywords: [], markup: true },
  vhdl: {
    lineComments: ["--"],
    strings: ['"'],
    keywords: ["library", "use", "entity", "is", "port", "in", "out", "inout", "end", "architecture", "of", "begin", "signal", "variable", "constant", "process", "if", "then", "else", "elsif", "case", "when", "others", "for", "loop", "while", "generate", "map", "component", "function", "return", "wait", "until", "after", "and", "or", "not", "xor", "nand", "nor"],
    types: ["std_logic", "std_logic_vector", "integer", "boolean", "bit", "bit_vector", "unsigned", "signed", "natural", "time"],
    ignoreCase: true,
  },
  verilog: {
    lineComments: ["//"],
    blockComments: [["/*", "*/"]],
    strings: ['"'],
    keywords: ["module", "endmodule", "input", "output", "inout", "wire", "reg", "assign", "always", "initial", "begin", "end", "if", "else", "case", "endcase", "default", "for", "while", "posedge", "negedge", "parameter", "localparam", "function", "endfunction", "generate", "endgenerate"],
    types: ["integer", "real", "time", "logic", "genvar"],
    preprocessor: true,
  },
  tex: { lineComments: ["%"], strings: [], keywords: [], texCommands: true },
};

/** Schreibweisen aus `lstlisting` (`language=C++`, `Python`, `TeX` …) → Name der Sprachtabelle. */
const ALIASES: Record<string, string> = {
  py: "python", python3: "python", "c++": "c++", cpp: "c++", cc: "c++", "c#": "java", js: "javascript", ts: "javascript", typescript: "javascript",
  sh: "bash", shell: "bash", zsh: "bash", octave: "matlab", latex: "tex", mysql: "sql", postgresql: "sql", xhtml: "html",
};

export function languageName(language: string | null | undefined): string | null {
  const key = String(language ?? "").trim().toLowerCase();
  if (!key) return null;
  const name = ALIASES[key] ?? key;
  return name in LANGUAGES ? name : null;
}

const IDENTIFIER_START = /[A-Za-z_]/;
const IDENTIFIER_PART = /[A-Za-z0-9_]/;
const DIGIT = /[0-9]/;

/** Länge einer Zahl (Dezimal, Hex, Gleitkomma, Exponent) ab `at`, 0 wenn dort keine beginnt. */
function numberLength(text: string, at: number): number {
  const rest = text.slice(at, at + 40);
  const match = /^(0[xX][0-9a-fA-F_]+|0[bB][01_]+|(?:\d[\d_]*\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)[uUlLfF]*/.exec(rest);
  return match && DIGIT.test(rest[0] === "." ? (rest[1] ?? "") : rest[0]) ? match[0].length : 0;
}

/** Zerlegt `text` für die Sprache `language`; Zeichen ohne Token bleiben unmarkiert. */
export function tokenize(text: string, language: string | null | undefined): Token[] {
  const name = languageName(language);
  if (!name || text.length > 60000) return [];
  const spec = LANGUAGES[name];
  const keywords = new Set(spec.ignoreCase ? spec.keywords.map((word) => word.toLowerCase()) : spec.keywords);
  const types = new Set(spec.ignoreCase ? (spec.types ?? []).map((word) => word.toLowerCase()) : (spec.types ?? []));
  const tokens: Token[] = [];
  const push = (from: number, to: number, kind: TokenKind) => {
    if (to > from) tokens.push({ from, to, kind });
  };
  let index = 0;
  let lineStart = true;
  while (index < text.length) {
    const character = text[index];
    if (character === "\n") {
      lineStart = true;
      index += 1;
      continue;
    }
    // Block- und Zeilenkommentare
    const block = spec.blockComments?.find(([open]) => text.startsWith(open, index));
    if (block) {
      const end = text.indexOf(block[1], index + block[0].length);
      const to = end < 0 ? text.length : end + block[1].length;
      push(index, to, "comment");
      index = to;
      lineStart = false;
      continue;
    }
    const line = spec.lineComments.find((prefix) => text.startsWith(prefix, index));
    if (line) {
      const end = text.indexOf("\n", index);
      const to = end < 0 ? text.length : end;
      push(index, to, "comment");
      index = to;
      continue;
    }
    if (spec.preprocessor && lineStart && character === "#") {
      const end = text.indexOf("\n", index);
      const to = end < 0 ? text.length : end;
      push(index, to, "meta");
      index = to;
      continue;
    }
    lineStart = lineStart && (character === " " || character === "\t");
    if (spec.markup) {
      if (character === "<") {
        const end = text.indexOf(">", index);
        const to = end < 0 ? text.length : end + 1;
        const inner = text.slice(index, to);
        // Tagname, Attribute und deren Werte getrennt markieren
        const name = /^<\/?[A-Za-z][\w:.-]*/.exec(inner);
        if (name) {
          push(index, index + name[0].length, "tag");
          const attribute = /([A-Za-z_:][\w:.-]*)(\s*=\s*)("[^"]*"|'[^']*')?/g;
          attribute.lastIndex = name[0].length;
          let found: RegExpExecArray | null;
          while ((found = attribute.exec(inner))) {
            push(index + found.index, index + found.index + found[1].length, "attribute");
            if (found[3]) push(index + found.index + found[1].length + found[2].length, index + found.index + found[0].length, "string");
          }
          if (inner.endsWith(">")) push(to - 1, to, "tag");
        }
        index = to;
        continue;
      }
      index += 1;
      continue;
    }
    // Zeichenketten (ohne Zeilenumbruch, außer dreifach/Backtick)
    const quote = spec.strings.find((q) => text.startsWith(q, index));
    if (quote) {
      const multiline = quote.length === 3 || quote === "`";
      let cursor = index + quote.length;
      while (cursor < text.length) {
        if (text[cursor] === "\\" && quote !== "'" ) {
          cursor += 2;
          continue;
        }
        if (text[cursor] === "\\" && quote === "'" && name !== "sql" && name !== "matlab") {
          cursor += 2;
          continue;
        }
        if (text.startsWith(quote, cursor)) {
          cursor += quote.length;
          break;
        }
        if (!multiline && text[cursor] === "\n") break;
        cursor += 1;
      }
      // MATLAB: `'` nach Name/Zahl/Klammer ist Transponieren, kein Text
      if (!(name === "matlab" && quote === "'" && index > 0 && /[\w)\]'.]/.test(text[index - 1]))) {
        push(index, Math.min(cursor, text.length), "string");
        index = Math.min(cursor, text.length);
        continue;
      }
    }
    if (spec.texCommands && character === "\\") {
      const match = /^\\([A-Za-z@]+|.)/.exec(text.slice(index, index + 40));
      if (match) {
        push(index, index + match[0].length, "keyword");
        index += match[0].length;
        continue;
      }
    }
    if (spec.shellVariables && character === "$") {
      const match = /^\$(\{[^}\n]*\}|[A-Za-z_][A-Za-z0-9_]*|[0-9@*#?$!-])/.exec(text.slice(index, index + 80));
      if (match) {
        push(index, index + match[0].length, "variable");
        index += match[0].length;
        continue;
      }
    }
    if (DIGIT.test(character) || (character === "." && DIGIT.test(text[index + 1] ?? ""))) {
      const length = numberLength(text, index);
      if (length > 0) {
        push(index, index + length, "number");
        index += length;
        continue;
      }
    }
    if (IDENTIFIER_START.test(character)) {
      let end = index + 1;
      while (end < text.length && IDENTIFIER_PART.test(text[end])) end += 1;
      const word = text.slice(index, end);
      const key = spec.ignoreCase ? word.toLowerCase() : word;
      if (keywords.has(key)) push(index, end, "keyword");
      else if (types.has(key)) push(index, end, "type");
      index = end;
      continue;
    }
    index += 1;
  }
  return tokens;
}
