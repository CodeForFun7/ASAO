import type {
  LoadImpactLevel,
  ProcessActivityState,
  ProcessCategory,
  ProcessStatus,
} from "./process";

export type SystemConditionState = "GOOD" | "ELEVATED" | "ATTENTION";

export type RecommendationPriority = "normal" | "interesting" | "important";

export type WidgetPositionPreset =
  | "top-left"
  | "top-right"
  | "bottom-left"
  | "bottom-right"
  | "custom";

export type ThemeMode = "dark" | "light" | "system";

export interface AsaoSettings {
  startWithWindows: boolean;
  widgetEnabled: boolean;
  launchWidgetOnStartup: boolean;
  alwaysOnTop: boolean;
  showRecommendations: boolean;
  notifications: boolean;
  widgetPosition: WidgetPositionPreset;
  customX: number | null;
  customY: number | null;
  widgetOpacity: number; // 60..100
  theme?: ThemeMode;
  /** Leftover cleanup skips folders with a file changed in the last N days (0 only in developer mode). */
  residualMinAgeDays: number;
  /** Forces dry run on the Debloat page, also in release builds. Edited in settings.json only. */
  bloatDryRun?: boolean;
  /** Listen for "Hey Cal" while ASAO is open. */
  heyCalEnabled?: boolean;
  /** Cal also answers out loud when the request was spoken. */
  voiceReplies?: boolean;
  /** Voice for spoken answers (see CAL_VOICES in types/voice.ts). */
  calVoice?: string;
}

export interface CompactProcessContext {
  pid: number;
  name: string;
  category: ProcessCategory;
  cpuPercent: number;
  sustainedCpuPercent?: number;
  memoryBytes: number;
  status: ProcessStatus;
  activityState?: ProcessActivityState;
  sustainedLoadSeconds?: number;
  impactLevel?: LoadImpactLevel;
}

export type RecommendationCategory = "process" | "startup" | "storage";

export interface WidgetRecommendation {
  id: string;
  category?: RecommendationCategory;
  subCategory?: string | null;
  title: string;
  message: string;
  priority: RecommendationPriority;
  actionLabel?: string | null;
  processPid: number | null;
  processName: string | null;
  startupItemId?: string | null;
  storagePath?: string | null;
  metricHighlight: string | null;
  impactLevel?: LoadImpactLevel | null;
  sustainedSeconds?: number | null;
}

export interface CategorizedRecommendations {
  processRecommendations: WidgetRecommendation[];
  startupRecommendations: WidgetRecommendation[];
  storageRecommendations: WidgetRecommendation[];
  combinedRecommendations: WidgetRecommendation[];
  timestampMs: number;
}

export interface WidgetSystemUpdate {
  cpuUsage: number;
  memoryUsage: number;
  memoryUsedBytes: number;
  memoryTotalBytes: number;
  gpuUsage: number;
  foregroundLoad?: number;
  backgroundLoad?: number;
  systemStrain?: number;
  userActive?: boolean;
  foregroundProcessName?: string | null;
  processCount: number;
  attentionCount: number;
  condition: SystemConditionState;
  conditionReason: string;
  recommendation: WidgetRecommendation;
  recommendations?: WidgetRecommendation[];
  topCpuProcesses: CompactProcessContext[];
  topMemoryProcesses: CompactProcessContext[];
  timestamp: number;
}

export interface WidgetHistorySample {
  timestamp: number;
  cpuUsage: number;
  memoryUsage: number;
}
