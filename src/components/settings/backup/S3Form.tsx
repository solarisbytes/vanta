import { useTranslation } from "react-i18next";
import { FormField, Input, Select } from "@/components/ui";
import type { BackupBackendConfig, S3AddressingStyle } from "@/types/vanta";

type S3Backend = Extract<BackupBackendConfig, { kind: "s3" }>;

export function S3Form({
  backend,
  onChange,
  secret,
  onSecretChange,
  savedSecretMatchesBackend,
}: {
  backend: S3Backend;
  onChange: (next: S3Backend) => void;
  secret: string;
  onSecretChange: (value: string) => void;
  savedSecretMatchesBackend: boolean;
}) {
  const { t } = useTranslation();

  return (
    <div className="space-y-3">
      <FormField
        label={t("settings.backup.connection.s3.endpointLabel")}
        hint={t("settings.backup.connection.s3.endpointHint")}
      >
        <Input
          aria-label={t("settings.backup.connection.s3.endpointAriaLabel")}
          placeholder="https://<accountid>.r2.cloudflarestorage.com"
          spellCheck={false}
          autoComplete="off"
          value={backend.endpoint}
          onChange={(event) => onChange({ ...backend, endpoint: event.target.value })}
        />
      </FormField>
      <div className="grid grid-cols-2 gap-3">
        <FormField label={t("settings.backup.connection.s3.regionLabel")}>
          <Input
            aria-label={t("settings.backup.connection.s3.regionAriaLabel")}
            placeholder="auto"
            spellCheck={false}
            autoComplete="off"
            value={backend.region}
            onChange={(event) => onChange({ ...backend, region: event.target.value })}
          />
        </FormField>
        <FormField label={t("settings.backup.connection.s3.bucketLabel")}>
          <Input
            aria-label={t("settings.backup.connection.s3.bucketAriaLabel")}
            placeholder="my-bucket"
            spellCheck={false}
            autoComplete="off"
            value={backend.bucket}
            onChange={(event) => onChange({ ...backend, bucket: event.target.value })}
          />
        </FormField>
      </div>
      <div className="grid grid-cols-2 gap-3">
        <FormField label={t("settings.backup.connection.s3.prefixLabel")}>
          <Input
            aria-label={t("settings.backup.connection.s3.prefixAriaLabel")}
            placeholder="vanta-mihomo-backup"
            spellCheck={false}
            autoComplete="off"
            value={backend.prefix}
            onChange={(event) => onChange({ ...backend, prefix: event.target.value })}
          />
        </FormField>
        <FormField label={t("settings.backup.connection.s3.addressingStyleLabel")}>
          <Select
            aria-label={t("settings.backup.connection.s3.addressingStyleAriaLabel")}
            value={backend.addressingStyle}
            onChange={(event) =>
              onChange({
                ...backend,
                addressingStyle: event.target.value as S3AddressingStyle,
              })
            }
          >
            <option value="auto">{t("settings.backup.connection.s3.addressingStyleAuto")}</option>
            <option value="path">{t("settings.backup.connection.s3.addressingStylePath")}</option>
            <option value="virtual">
              {t("settings.backup.connection.s3.addressingStyleVirtual")}
            </option>
          </Select>
        </FormField>
      </div>
      <FormField label={t("settings.backup.connection.s3.accessKeyIdLabel")}>
        <Input
          aria-label={t("settings.backup.connection.s3.accessKeyIdAriaLabel")}
          autoComplete="off"
          spellCheck={false}
          value={backend.accessKeyId}
          onChange={(event) => onChange({ ...backend, accessKeyId: event.target.value })}
        />
      </FormField>
      <FormField
        label={t("settings.backup.connection.s3.secretKeyLabel")}
        hint={t("settings.backup.connection.s3.secretKeyHint")}
      >
        <Input
          aria-label={t("settings.backup.connection.s3.secretKeyAriaLabel")}
          type="password"
          autoComplete="new-password"
          placeholder={
            savedSecretMatchesBackend
              ? t("settings.backup.connection.s3.secretKeySavedPlaceholder")
              : t("settings.backup.connection.s3.secretKeyPlaceholder")
          }
          value={secret}
          onChange={(event) => onSecretChange(event.target.value)}
        />
      </FormField>
    </div>
  );
}
