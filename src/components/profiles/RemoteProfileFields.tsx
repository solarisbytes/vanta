import { useTranslation } from "react-i18next";
import { FormField, Input, Textarea } from "@/components/ui";

export function RemoteProfileFields({
  url,
  name,
  headersText,
  disabled,
  onUrlChange,
  onNameChange,
  onHeadersChange,
  onError,
  onSubmit,
}: {
  url: string;
  name: string;
  headersText?: string;
  disabled: boolean;
  onUrlChange: (value: string) => void;
  onNameChange: (value: string) => void;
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
