<script lang="ts" setup>
/**
 * BA 弹窗：标题带（居中标题 + 短黄线 + 无框叉）+ 浅灰内容区 + 底部操作区。
 *
 * 用原生 <dialog> 承担焦点约束与 Escape；滚动只发生在内容区，
 * 标题带与操作区固定。长表单因此不会被整窗滚走。
 */
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import BaIcon from "./BaIcon.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    /** 宽窗 */
    wide?: boolean;
    /** 点遮罩关闭 */
    closeOnOverlay?: boolean;
  }>(),
  { wide: false, closeOnOverlay: true },
);

const emit = defineEmits<{ (event: "close"): void }>();

const dialogRef = ref<HTMLDialogElement | null>(null);

function sync(open: boolean) {
  const element = dialogRef.value;
  if (!element) return;
  if (open && !element.open) {
    element.showModal();
  } else if (!open && element.open) {
    element.close();
  }
}

watch(() => props.open, () => void nextTick(() => sync(props.open)), { immediate: true });

function onNativeClose() {
  // close 事件异步派发；忽略父组件发起的关闭以及重新打开前排队的旧事件。
  if (props.open && dialogRef.value && !dialogRef.value.open) emit("close");
}

function onCancel(event: Event) {
  // 交给上层决定是否关闭（父组件可能正在保存）。
  event.preventDefault();
  emit("close");
}

function requestClose() {
  emit("close");
}

onBeforeUnmount(() => {
  const element = dialogRef.value;
  if (element?.open) element.close();
});
</script>

<template>
  <dialog
    ref="dialogRef"
    class="ba-theme ba-dialog"
    :class="{ 'ba-dialog--wide': wide }"
    :aria-label="title"
    @close="onNativeClose"
    @cancel="onCancel"
    @click="closeOnOverlay && $event.target === $event.currentTarget && requestClose()"
  >
    <header class="ba-dialog__header">
      <h2 class="ba-heading">{{ title }}</h2>
      <button type="button" class="ba-dialog__close" aria-label="关闭" @click="requestClose">
        <BaIcon name="close" :size="26" />
      </button>
    </header>

    <div class="ba-dialog__body">
      <slot />
    </div>

    <footer v-if="$slots.footer" class="ba-dialog__footer">
      <slot name="footer" />
    </footer>
  </dialog>
</template>

<style scoped>
.ba-dialog {
  position: relative;
}

.ba-dialog__body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.ba-dialog__footer {
  justify-content: flex-end;
}
</style>
