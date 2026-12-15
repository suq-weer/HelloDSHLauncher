import { isAlias, isMap, isScalar, isSeq, parseDocument } from "yaml";

export interface VisualField {
  label: string;
  kind: "map" | "seq" | "bool" | "number" | "str" | "null" | "raw";
  text?: string;
  children?: VisualField[];
  range?: [number, number];
}

// 修改普通标量时只替换该节点的源码区间，不重新序列化文档。
export function visualFields(text: string): VisualField[] | null {
  const doc = parseDocument(text, { intAsBigInt: true, prettyErrors: false });
  if (doc.errors.length) return null;
  let budget = 1500;
  function visit(node: unknown, label: string, depth = 0): VisualField {
    if (--budget < 0 || depth > 24) throw new Error("配置树超出显示限制");
    if (isMap(node)) {
      return { label, kind: "map", children: node.items.map(({ key, value }) =>
        visit(value, isScalar(key) ? String(key.value) : "复杂键", depth + 1)) };
    }
    if (isSeq(node)) {
      return { label, kind: "seq", children: node.items.map((value, index) => visit(value, `[${index}]`, depth + 1)) };
    }
    if (isScalar(node)) {
      const { value, range } = node;
      const source = range ? text.slice(range[0], range[1]) : "";
      const kind = node.tag ? "raw" : value == null ? "null" : typeof value === "boolean" ? "bool"
        : typeof value === "number" || typeof value === "bigint" ? "number" : "str";
      const editable = range && source && !node.tag && !/[\r\n]/.test(source) && kind !== "null";
      return { label, kind, text: node.tag ? `${node.tag} ${source}` : String(value ?? "null"),
        range: editable ? [range[0], range[1]] : undefined };
    }
    return { label, kind: isAlias(node) ? "raw" : "null", text: isAlias(node) ? `*${node.source}` : "null" };
  }
  if (!doc.contents) return [];
  try {
    const root = visit(doc.contents, "根节点");
    return root.kind === "map" ? root.children! : [root];
  } catch {
    return null;
  }
}

export function replaceVisualField(text: string, field: VisualField, value: string): string {
  if (!field.range) throw new Error("该字段需要在原文中编辑");
  let replacement = value;
  if (field.kind === "str") replacement = JSON.stringify(value);
  else if (field.kind === "number" && !/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(value)) {
    throw new Error("请输入十进制数字");
  } else if (field.kind === "bool" && value !== "true" && value !== "false") {
    throw new Error("请选择开或关");
  }
  return text.slice(0, field.range[0]) + replacement + text.slice(field.range[1]);
}
