import { timeoutSetting } from "./settings";
import type { ToolUiDefinition } from "./types";
export default {
  name: "get_time", order: 35, title: "Time", description: "The current time, here or in another city.",
  createSettings: (context) => timeoutSetting({ name: "get_time", label: "Time", defaultSeconds: 5, maxSeconds: 300 }, context),
} satisfies ToolUiDefinition;
