import { useTranslation } from "react-i18next";
import { FormField, Input, SegmentedControl, Textarea } from "@/components/ui";
import type { ProfileFetchMode } from "@/types/vanta";

export function RemoteProfileFields({
  url,
  name,
  userAgent,
  fetchMode = "auto",
  headersText,
  disabled,
  onUrlChange,
  onNameChange,
  onUserAgentChange,
  onFetchModeChange,
  onHeadersChange,
  onError,
  onSubmit,
}: {
  url: string;
  name: string;
  userAgent?: string;
  fetchMode?: ProfileFetchMode;
  headersText?: string;
  disabled: boolean;
  onUrlChange: (value: string) => void;
  onNameChange: (value: string) => void;
  onUserAgentChange?: (value: string) => void;
  onFetchModeChange?: (value: ProfileFetchMode) => void;
  onHeadersChange?: (value: string) => void;
  onError: (message: string | null) => void;
  onSubmit: () => void;
}) {
  const { t } = useTranslation();
  return (
    <>
      <FormField
        label={
          <>
            {t("profiles.fields.url")} <span className="text-danger">*</span>
          </>
        }
        htmlFor="profile-remote-url"
      >
        <Input
          id="profile-remote-url"
          autoFocus
          value={url}
          disabled={disabled}
          onChange={(e) => {
            onUrlChange(e.target.value);
            onError(null);
          }}
          onKeyDown={(e) => e.key === "Enter" && onSubmit()}
          size="lg"
          placeholder="https://example.com/api/v1/client/subscribe?token=..."
          mono
        />
      </FormField>
      <FormField label={t("profiles.fields.nameOptional")} htmlFor="profile-remote-name">
        <Input
          id="profile-remote-name"
          value={name}
          disabled={disabled}
          onChange={(e) => onNameChange(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && onSubmit()}
          placeholder={t("profiles.fields.namePlaceholder")}
          size="lg"
        />
      </FormField>
      {onFetchModeChange && (
        // Not a <label>: it would name every radio after the group label
        // instead of the option's own visible text.
        <div className="space-y-1.5">
          <span className="block text-xs font-medium text-fg-secondary">
            {t("profiles.fields.fetchMode")}
          </span>
          <SegmentedControl<ProfileFetchMode>
            value={fetchMode}
            disabled={disabled}
            ariaLabel={t("profiles.fields.fetchModeAria")}
            options={[
              { id: "auto", label: t("profiles.fields.fetchModes.auto") },
              { id: "proxy", label: t("profiles.fields.fetchModes.proxy") },
              { id: "direct", label: t("profiles.fields.fetchModes.direct") },
            ]}
            onChange={onFetchModeChange}
          />
        </div>
      )}
      {onUserAgentChange && (
        <FormField label={t("profiles.fields.userAgent")} htmlFor="profile-remote-ua">
          <Input
            id="profile-remote-ua"
            value={userAgent ?? ""}
            disabled={disabled}
            onChange={(e) => {
              onUserAgentChange(e.target.value);
              onError(null);
            }}
            onKeyDown={(e) => e.key === "Enter" && onSubmit()}
            placeholder={t("profiles.fields.userAgentPlaceholder")}
            size="lg"
            mono
          />
        </FormField>
      )}
      {onHeadersChange && (
        <FormField label={t("profiles.fields.headers")} htmlFor="profile-remote-headers">
          <Textarea
            id="profile-remote-headers"
            value={headersText ?? ""}
            disabled={disabled}
            onChange={(e) => {
              onHeadersChange(e.target.value);
              onError(null);
            }}
            placeholder={t("profiles.fields.headersPlaceholder")}
            mono
            className="min-h-16 bg-subtle text-caption"
          />
          <p className="mt-1 text-caption leading-4 text-fg-muted">
            {t("profiles.fields.headersHint")}
          </p>
        </FormField>
      )}
    </>
  );
}
