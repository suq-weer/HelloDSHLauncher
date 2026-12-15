#!/usr/bin/env python3
"""查 dsh 内置模型目录，确认某个模型的输入模态与容量。

用法：
    python3 tools/model-lookup.py <关键词> [更多关键词...]

例：
    python3 tools/model-lookup.py DeepSeek-V4.1-Flash-1017
    python3 tools/model-lookup.py hy4 mimo minimax

数据源是已安装 dsh 自带的 pi-ai 目录（每个提供商一个 JSON）。
这是 dsh 判断模型能力时用的同一份数据，所以比查各家文档更贴近实际。

目录位置按以下顺序找，第一个存在的生效：
  1. $DSHL_PI_AI_DIR
  2. /opt/dsh-desktop-linux-bin/resources/app/dsh/node_modules/@earendil-works/pi-ai/dist/providers/data
  3. ~/.local/share/dshl/versions/*/node_modules/@earendil-works/pi-ai/dist/providers/data
"""

from __future__ import annotations

import glob
import json
import os
import sys


def find_data_dir() -> str | None:
    """按优先级找目录数据所在位置。"""
    candidates = [
        os.environ.get("DSHL_PI_AI_DIR"),
        "/opt/dsh-desktop-linux-bin/resources/app/dsh/node_modules/@earendil-works/pi-ai/dist/providers/data",
    ]
    candidates.extend(
        glob.glob(
            os.path.expanduser(
                "~/.local/share/dshl/versions/*/node_modules/@earendil-works/pi-ai/dist/providers/data"
            )
        )
    )
    for path in candidates:
        if path and os.path.isdir(path):
            return path
    return None


def load_rows(data_dir: str) -> list[dict]:
    """读出全部带 input 字段的模型记录。"""
    rows: list[dict] = []
    for file in glob.glob(os.path.join(data_dir, "*.json")):
        try:
            with open(file, encoding="utf-8") as handle:
                document = json.load(handle)
        except (OSError, json.JSONDecodeError):
            continue
        provider_file = os.path.basename(file)[:-5]
        for api, models in document.items():
            if not isinstance(models, dict):
                continue
            for key, entry in models.items():
                if not isinstance(entry, dict) or "input" not in entry:
                    continue
                rows.append(
                    {
                        "id": str(entry.get("id") or key),
                        "name": entry.get("name") or "",
                        "input": entry["input"],
                        "context": entry.get("contextWindow"),
                        "max": entry.get("maxTokens"),
                        "api": api,
                        "provider": provider_file,
                    }
                )
    return rows


def normalize(text: str) -> str:
    """去掉分隔符并转小写，用于宽松匹配。"""
    for ch in " -_./@:":
        text = text.replace(ch, "")
    return text.lower()


def human(value: int | None) -> str:
    """把 token 数写成 1M / 384K 这种形式。"""
    if not value:
        return "-"
    if value % (1024 * 1024) == 0:
        return f"{value // (1024 * 1024)}M"
    if value % 1024 == 0:
        return f"{value // 1024}K"
    return str(value)


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 1

    data_dir = find_data_dir()
    if data_dir is None:
        print("找不到 pi-ai 模型目录。请确认 dsh 已安装，或设置 DSHL_PI_AI_DIR。")
        return 1

    rows = load_rows(data_dir)
    print(f"数据源：{data_dir}")
    print(f"共 {len(rows)} 条模型记录\n")

    for keyword in sys.argv[1:]:
        needle = normalize(keyword)
        hits = [
            row
            for row in rows
            if needle in normalize(row["id"]) or needle in normalize(row["name"])
        ]
        print(f"=== {keyword}：{len(hits)} 条 ===")
        if not hits:
            print("  （目录里没有；这个模型需要按官方文档手填）\n")
            continue

        # 输入模态去重汇总，一眼看出是不是多模态
        modalities = sorted({",".join(sorted(row["input"])) for row in hits})
        print(f"  输入模态：{' / '.join(modalities)}")
        for row in hits[:8]:
            print(
                f"    {row['id']:<44} input={','.join(row['input']):<12}"
                f" ctx={human(row['context']):<6} max={human(row['max']):<6} [{row['provider']}]"
            )
        if len(hits) > 8:
            print(f"    …还有 {len(hits) - 8} 条")
        print()

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
