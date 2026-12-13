cask "nexa-meter-studio" do
  version "0.2.0"
  sha256 :no_check # Replace with SHA256 from release-manifest.json on release publish

  url "https://github.com/cautonwong/nexa/releases/download/v#{version}/NexaMeterStudio-#{version}-aarch64.dmg"
  name "Nexa Meter Studio"
  desc "Native GPUI Smart Meter, DL/T645-2007, Modbus & DLMS/COSEM Workbench with MCP 2026-07-28"
  homepage "https://github.com/cautonwong/nexa"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  app "Nexa Meter Studio.app"

  zap trash: [
    "~/Library/Application Support/com.nexa.meter-studio",
    "~/Library/Caches/com.nexa.meter-studio",
    "~/Library/Preferences/com.nexa.meter-studio.plist",
  ]
end
