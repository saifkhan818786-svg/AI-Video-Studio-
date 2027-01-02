import path from "node:path";

const application = path.resolve("src-tauri/target/debug/ai-video-studio");

export const config = {
  runner: "local",
  specs: ["./e2e/**/*.spec.mjs"],
  maxInstances: 1,
  services: [
    [
      "@wdio/tauri-service",
      {
        appBinaryPath: application,
        driverProvider: "embedded",
      },
    ],
  ],
  capabilities: [
    {
      browserName: "tauri",
      "tauri:options": {
        application,
      },
    },
  ],
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: {
    timeout: 120000,
  },
  logLevel: "info",
  waitforTimeout: 15000,
  connectionRetryTimeout: 90000,
  connectionRetryCount: 2,
};
