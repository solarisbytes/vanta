import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { SoftwareUpdateSection } from "./SoftwareUpdateSection";

beforeEach(() => {
  useAppStore.setState({
    appUpdateStatus: {
      currentVersion: "0.4.0",
      latestVersion: "0.4.1",
      updateAvailable: true,
      autoCheck: true,
      updateIntervalHours: 24,
      lastCheckedAt: Date.now(),
      releaseNotes: "- fix(settings): restore search results",
      releaseDate: null,
      restartRequired: false,
      source: "test",
    },
    appUpdateChecking: false,
    appUpdateInstalling: true,
    appUpdateProgress: {
      stage: "downloading",
      version: "0.4.1",
      downloaded: 5 * 1024 * 1024,
      total: 20 * 1024 * 1024,
    },
  });
});

describe("SoftwareUpdateSection", () => {
  it("shows downloaded and total update size while downloading", () => {
    render(<SoftwareUpdateSection />);

    expect(screen.getByText("25% · 5.0 MB / 20.0 MB")).toBeTruthy();
  });

  it("falls back to downloaded bytes when the total size is unknown", () => {
    useAppStore.setState({
      appUpdateProgress: {
        stage: "downloading",
        version: "0.4.1",
        downloaded: 5 * 1024 * 1024,
        total: null,
      },
    });
    render(<SoftwareUpdateSection />);

    expect(screen.getByText("5.0 MB")).toBeTruthy();
  });

  it("shows the dev suffix for debug and local builds", () => {
    useAppStore.setState({
      appUpdateInstalling: false,
      appUpdateProgress: null,
      appUpdateStatus: {
        currentVersion: "0.7.0-dev",
        latestVersion: "0.7.0-dev",
        updateAvailable: false,
        autoCheck: true,
        updateIntervalHours: 24,
        lastCheckedAt: 0,
        releaseNotes: null,
        releaseDate: null,
        restartRequired: false,
        source: "test",
      },
    });
    render(<SoftwareUpdateSection />);

    expect(screen.getByText("v0.7.0-dev")).toBeTruthy();
  });

  it("shows the release notes for an available update", () => {
    useAppStore.setState({ appUpdateInstalling: false, appUpdateProgress: null });
    render(<SoftwareUpdateSection />);

    expect(screen.getByText("更新说明")).toBeTruthy();
    expect(screen.getByText("- fix(settings): restore search results")).toBeTruthy();
  });
});
