import "i18next";
import type { resources } from "./resources";

type DefaultResources = (typeof resources)["zh-CN"];

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "translation";
    resources: DefaultResources;
  }
}
