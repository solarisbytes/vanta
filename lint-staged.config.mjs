export default {
  // Format staged files in place; lint-staged re-stages the result.
  "*.{ts,tsx,js,jsx,mjs,cjs,json,css,html,md,yml,yaml}": "prettier --write",
  "*.rs": "rustfmt --edition 2021 --config skip_children=true",
};
