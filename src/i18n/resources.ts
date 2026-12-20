import zhTranslation from "./locales/zh-CN.json";
import enTranslation from "./locales/en-US.json";

type LocaleShape<T> = {
  [K in keyof T]: T[K] extends string ? string : LocaleShape<T[K]>;
};

export const resources = {
  "zh-CN": {
    translation: zhTranslation,
  },
  "en-US": {
    translation: enTranslation satisfies LocaleShape<typeof zhTranslation>,
  },
} as const;
