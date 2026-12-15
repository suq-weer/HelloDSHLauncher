<script lang="ts" setup>
/**
 * BA 按钮。
 *
 * 底色只有四种：青蓝（主操作）、浅蓝（次操作）、白、黄（确认）。
 * 藏青只作文字与描边，不做按钮底色。角度默认 10°，密集工具栏可用 0°。
 */
import BaIcon from "./BaIcon.vue";

const props = withDefaults(
  defineProps<{
    /** 主操作 / 次操作 / 白底 / 黄色确认 / 无框文字 */
    variant?: "primary" | "secondary" | "white" | "accent" | "ghost" | "outline";
    /** 斜角：10° 通用，0° 平直工具栏，30° 入口卡 */
    angle?: "10" | "0" | "30";
    size?: "sm" | "md" | "lg";
    /** 只放图标 */
    iconOnly?: boolean;
    /** 块级铺满 */
    block?: boolean;
    /** 加载中：阻止重复提交 */
    loading?: boolean;
    disabled?: boolean;
    type?: "button" | "submit";
    /** 前置图标名（BaIcon 里的键） */
    icon?: string;
    /** 图标在文字之后 */
    iconTrailing?: boolean;
    ariaLabel?: string;
    title?: string;
  }>(),
  {
    variant: "primary",
    angle: "10",
    size: "md",
    iconOnly: false,
    block: false,
    loading: false,
    disabled: false,
    type: "button",
    icon: "",
    iconTrailing: false,
    ariaLabel: "",
    title: "",
  },
);

const classes = () => {
  const list = ["ba-button"];
  if (props.variant === "secondary") list.push("ba-button--secondary");
  if (props.variant === "white") list.push("ba-button--white");
  if (props.variant === "accent") list.push("ba-button--accent");
  if (props.variant === "ghost") list.push("ba-button--ghost");
  if (props.variant === "outline") list.push("ba-button--outline");
  if (props.angle === "0") list.push("ba-button--flat");
  if (props.angle === "30") list.push("ba-button--card");
  if (props.size === "sm") list.push("ba-button--sm");
  if (props.size === "lg") list.push("ba-button--lg");
  if (props.iconOnly) list.push("ba-button--icon");
  if (props.block) list.push("ba-button--block");
  if (props.loading) list.push("ba-button--loading");
  return list.join(" ");
};
</script>

<template>
  <button
    :type="type"
    :class="classes()"
    :disabled="disabled || loading"
    :aria-label="ariaLabel || undefined"
    :title="title || undefined"
    :aria-busy="loading ? 'true' : undefined"
  >
    <BaIcon v-if="icon && !iconTrailing" :name="icon" :size="size === 'sm' ? 16 : 18" />
    <span v-if="!iconOnly" class="ba-button__text"><slot /></span>
    <BaIcon v-if="icon && iconTrailing" :name="icon" :size="size === 'sm' ? 16 : 18" />
  </button>
</template>

<style scoped>
.ba-button {
  /* 密集工具栏里按钮不能被挤窄到换行 */
  flex: none;
}

.ba-button__text {
  display: inline-block;
  min-width: 0;
  white-space: nowrap;
}
</style>
