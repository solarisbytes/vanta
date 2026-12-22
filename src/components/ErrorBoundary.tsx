import { Component, type ErrorInfo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Button, Num } from "@/components/ui";
import { reportFrontendError } from "@/services/tauri";

interface BoundaryLabels {
  title: string;
  description: string;
  reload: string;
  copy: string;
  copied: string;
  copyFailed: string;
}

interface BoundaryProps {
  labels: BoundaryLabels;
  children: ReactNode;
}

interface BoundaryState {
  error: Error | null;
  copied: boolean;
  copyFailed: boolean;
}

class ErrorBoundaryInner extends Component<BoundaryProps, BoundaryState> {
  state: BoundaryState = { error: null, copied: false, copyFailed: false };

  static getDerivedStateFromError(error: Error): Partial<BoundaryState> {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("[vanta] render error", error, info.componentStack);
    void reportFrontendError(
      [error.message, error.stack ?? "", info.componentStack ?? ""].join("\n")
    ).catch(() => {});
  }

  private diagnostics(): string {
    const error = this.state.error;
    return [
      `time: ${new Date().toISOString()}`,
      `message: ${error?.message ?? "unknown"}`,
      `stack:\n${error?.stack ?? "—"}`,
      `ua: ${typeof navigator !== "undefined" ? navigator.userAgent : "—"}`,
      `url: ${typeof window !== "undefined" ? window.location.href : "—"}`,
    ].join("\n");
  }

  private handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(this.diagnostics());
      this.setState({ copied: true, copyFailed: false });
      window.setTimeout(() => this.setState({ copied: false }), 2000);
    } catch {
      this.setState({ copied: false, copyFailed: true });
      window.setTimeout(() => this.setState({ copyFailed: false }), 2000);
    }
  };

  render() {
    const { labels, children } = this.props;
    const { error, copied, copyFailed } = this.state;
    if (!error) return children;

    let copyLabel = labels.copy;
    if (copied) copyLabel = labels.copied;
    else if (copyFailed) copyLabel = labels.copyFailed;

    return (
      <div className="flex min-h-[240px] flex-col items-start gap-3 rounded-lg border border-danger/30 bg-danger-soft p-5">
        <div>
          <h2 className="text-title font-semibold text-fg">{labels.title}</h2>
          <p className="mt-1 text-xs leading-5 text-fg-secondary">{labels.description}</p>
        </div>
        <Num
          as="pre"
          className="max-h-48 w-full overflow-auto rounded-md bg-subtle p-3 text-caption leading-relaxed text-fg-muted"
        >
          {error.message || String(error)}
        </Num>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="primary" onClick={() => window.location.reload()}>
            {labels.reload}
          </Button>
          <Button size="sm" variant="secondary" onClick={() => void this.handleCopy()}>
            {copyLabel}
          </Button>
        </div>
      </div>
    );
  }
}

export function AppErrorBoundary({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  return (
    <ErrorBoundaryInner
      labels={{
        title: t("common.errorBoundary.title"),
        description: t("common.errorBoundary.description"),
        reload: t("common.errorBoundary.reload"),
        copy: t("common.errorBoundary.copy"),
        copied: t("common.errorBoundary.copied"),
        copyFailed: t("common.errorBoundary.copyFailed"),
      }}
    >
      {children}
    </ErrorBoundaryInner>
  );
}
