import { EditorState, Extension } from "@codemirror/state";
import { EditorView, drawSelection, highlightSpecialChars, lineNumbers } from "@codemirror/view";
import { HighlightStyle, LanguageSupport, syntaxHighlighting } from "@codemirror/language";
import { MergeView, goToNextChunk, goToPreviousChunk, unifiedMergeView } from "@codemirror/merge";
import { tags } from "@lezer/highlight";

export type DiffMode = "split" | "inline";

const javascript = (options = {}) => import("@codemirror/lang-javascript").then((m) => m.javascript(options));

const LANGUAGES: Record<string, () => Promise<LanguageSupport>> = {
  ts: () => javascript({ typescript: true }),
  tsx: () => javascript({ typescript: true, jsx: true }),
  js: () => javascript(),
  jsx: () => javascript({ jsx: true }),
  mjs: () => javascript(),
  cjs: () => javascript(),
  rs: () => import("@codemirror/lang-rust").then((m) => m.rust()),
  py: () => import("@codemirror/lang-python").then((m) => m.python()),
  json: () => import("@codemirror/lang-json").then((m) => m.json()),
  css: () => import("@codemirror/lang-css").then((m) => m.css()),
  html: () => import("@codemirror/lang-html").then((m) => m.html()),
  md: () => import("@codemirror/lang-markdown").then((m) => m.markdown()),
};

export async function loadLanguage(path: string): Promise<LanguageSupport | undefined> {
  const extension = /\.([^./]+)$/.exec(path)?.[1].toLowerCase();
  return extension ? LANGUAGES[extension]?.() : undefined;
}

const theme = EditorView.theme(
  {
    "&": { backgroundColor: "#1e1e1e", color: "#d4d4d4", fontSize: "12px", height: "100%" },
    ".cm-scroller": { fontFamily: "Menlo, monospace", lineHeight: "1.5" },
    ".cm-gutters": { backgroundColor: "#1e1e1e", color: "#6e7681", border: "none" },
    ".cm-collapsedLines": { backgroundColor: "#252526", color: "#888" },
  },
  { dark: true },
);

const highlight = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier, tags.controlKeyword], color: "#569cd6" },
  { tag: [tags.string, tags.special(tags.string)], color: "#ce9178" },
  { tag: [tags.comment, tags.lineComment, tags.blockComment], color: "#6a9955" },
  { tag: [tags.number, tags.bool, tags.null], color: "#b5cea8" },
  { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: "#dcdcaa" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "#4ec9b0" },
  { tag: [tags.variableName, tags.propertyName, tags.attributeName], color: "#9cdcfe" },
  { tag: [tags.tagName, tags.heading], color: "#569cd6", fontWeight: "bold" },
]);

const COLLAPSE = { margin: 3, minSize: 4 };
const DIFF_CONFIG = { timeout: 1000 };

export class ReviewEditor {
  private merge?: MergeView;
  private unified?: EditorView;
  private readonly extensions: Extension[];

  constructor(
    private readonly parent: HTMLElement,
    private readonly before: string,
    private readonly after: string,
    language: LanguageSupport | undefined,
    mode: DiffMode,
  ) {
    this.extensions = [
      lineNumbers(),
      highlightSpecialChars(),
      drawSelection(),
      EditorState.readOnly.of(true),
      theme,
      syntaxHighlighting(highlight),
      ...(language ? [language] : []),
    ];
    this.setMode(mode);
  }

  setMode(mode: DiffMode): void {
    this.destroy();
    const extensions = this.extensions;
    if (mode === "split") {
      this.merge = new MergeView({
        a: { doc: this.before, extensions },
        b: { doc: this.after, extensions },
        parent: this.parent,
        collapseUnchanged: COLLAPSE,
        highlightChanges: true,
        gutter: true,
        diffConfig: DIFF_CONFIG,
      });
    } else {
      this.unified = new EditorView({
        parent: this.parent,
        doc: this.after,
        extensions: [...extensions, unifiedMergeView({ original: this.before, mergeControls: false, collapseUnchanged: COLLAPSE, diffConfig: DIFF_CONFIG })],
      });
    }
  }

  next(): void {
    this.go(goToNextChunk);
  }

  previous(): void {
    this.go(goToPreviousChunk);
  }

  destroy(): void {
    this.merge?.destroy();
    this.unified?.destroy();
    this.merge = this.unified = undefined;
  }

  private go(command: (view: EditorView) => boolean): void {
    const view = this.view();
    command(view);
    view.focus();
  }

  private view(): EditorView {
    if (this.merge) return this.merge.a.hasFocus ? this.merge.a : this.merge.b;
    return this.unified!;
  }
}
