import { useTranslation } from "react-i18next";
import { FileUp } from "lucide-react";
import { FileButton, FormField, Icon, Input, Textarea } from "@/components/ui";
import { MAX_PROFILE_BYTES } from "@/lib/defaults";

export function LocalProfileFields({
  name,
  yaml,
  localCount,
  disabled,
  onNameChange,
  onYamlChange,
  onError,
}: {
  name: string;
  yaml: string;
  localCount: number;
  disabled: boolean;
  onNameChange: (value: string) => void;
  onYamlChange: (value: string) => void;
  onError: (message: string | null) => void;
}) {
  const { t } = useTranslation();
  const handleFileChange = async (file: File | undefined) => {
    if (!file) return;
    if (file.size > MAX_PROFILE_BYTES) {
      onError(t("profiles.errors.fileTooLarge"));
      return;
    }
    try {
      const text = await file.text();
      onYamlChange(text);
      if (!name.trim()) {
        onNameChange(file.name.replace(/\.(ya?ml)$/i, ""));
      }
      onError(null);
    } catch {
      onError(t("profiles.errors.fileReadFailed"));
    }
  };

  return (
    <>
      <div className="flex flex-wrap items-end gap-2.5">
        <FormField
          label={t("profiles.fields.profileName")}
          htmlFor="profile-local-name"
          className="min-w-[200px] flex-1"
        >
          <Input
            id="profile-local-name"
            value={name}
            disabled={disabled}
            onChange={(e) => onNameChange(e.target.value)}
            placeholder={t("profiles.defaults.localName", { number: localCount + 1 })}
          />
        </FormField>
        <div>
          <FileButton
            accept=".yaml,.yml,text/yaml"
            disabled={disabled}
            onFileChange={(file) => void handleFileChange(file)}
          >
            <Icon icon={FileUp} />
            {t("profiles.local.importFile")}
          </FileButton>
        </div>
      </div>
      <FormField label={t("profiles.fields.yamlContent")} htmlFor="profile-local-yaml">
        <Textarea
          id="profile-local-yaml"
          value={yaml}
          disabled={disabled}
          onChange={(e) => {
            onYamlChange(e.target.value);
            onError(null);
          }}
          rows={11}
          spellCheck={false}
          mono
          className="leading-relaxed"
        />
      </FormField>
    </>
  );
}
