import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { GeodataSection } from "./GeodataSection";

beforeEach(() => {
  useAppStore.setState({
    geodataAutoUpdate: true,
    geodataUpdateIntervalHours: 24,
    geodataUpdating: false,
    geodataStatus: {
      autoUpdate: true,
      updateIntervalHours: 24,
      source: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest",
      files: [
        {
          name: "geoip.metadb",
          label: "GeoIP",
          present: true,
          optional: false,
          sizeBytes: 1024,
          updatedAt: Date.now(),
        },
        {
          name: "ASN.mmdb",
          label: "ASN",
          present: false,
          optional: true,
          sizeBytes: 0,
          updatedAt: 0,
        },
      ],
    },
  });
});

describe("GeodataSection", () => {
  it("labels an absent optional database as on-demand instead of missing", () => {
    render(<GeodataSection />);

    expect(screen.getByText("按需下载")).toBeTruthy();
    expect(screen.getByText("使用 IP-ASN 规则时下载")).toBeTruthy();
    expect(screen.queryByText("缺失")).toBeNull();
  });
});
