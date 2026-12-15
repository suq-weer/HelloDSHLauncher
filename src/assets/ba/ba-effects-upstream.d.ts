/*
 * ba-click-fx 上游引擎的接入层类型声明。
 *
 * 引擎本体是未修改的第三方源码（见 vendor/ba-click-fx/LICENSE），
 * 这里只描述宿主用到的 install 接口。
 */
export interface BaEffectsOptions {
  /** 事件根，默认 document。 */
  root?: Document | Element;
  /** 关掉光效。 */
  enabled?: boolean;
}

export interface BaEffectsApi {
  ready(): Promise<unknown>;
  clear(): void;
  emit(x: number, y: number): Promise<void>;
  setEnabled(value: boolean): void;
  destroy(): void;
}

export function install(options?: BaEffectsOptions): BaEffectsApi;
