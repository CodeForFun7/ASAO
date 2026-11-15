// Mirrors src-tauri/src/telemetry/model.rs and the collector structs it embeds (serde camelCase).
// A value that is null is not available on this PC. The page shows it as N/A or Unsupported.
import type { BatteryStatus } from "./battery";

export type Severity = "info" | "warning" | "critical";

export type RangeId = "1m" | "5m" | "15m" | "1h" | "24h" | "session";

// -- CPU ---------------------------------------------------------------------------------------
export interface CpuTelemetry {
  name: string | null;
  logicalProcessors: number;
  usage: number;
  perCore: number[];
  frequencyMhz: number | null;
  baseMhz: number | null;
  maxMhz: number | null;
  powerW: number | null;
  temperatureC: number | null;
  temperatureSource: string | null;
  userPercent: number;
  kernelPercent: number;
  interruptPercent: number;
}

// -- Memory ------------------------------------------------------------------------------------
export interface Pressure {
  score: number;
  level: "low" | "moderate" | "high" | "critical";
  reason: string;
}

export interface MemoryTelemetry {
  totalBytes: number;
  usedBytes: number;
  availableBytes: number;
  activeBytes: number;
  modifiedBytes: number | null;
  standbyBytes: number | null;
  freeBytes: number | null;
  cachedBytes: number | null;
  committedBytes: number | null;
  commitLimitBytes: number | null;
  commitPeakBytes: number | null;
  pageFileUsedBytes: number | null;
  pageFileTotalBytes: number | null;
  pagesInputPerSec: number | null;
  usagePercent: number;
  commitPercent: number | null;
  pageFilePercent: number | null;
  pressure: Pressure;
}

// -- GPU ---------------------------------------------------------------------------------------
export interface GpuAdapterTelemetry {
  name: string;
  vendor: string;
  usagePercent: number | null;
  usage3dPercent: number | null;
  usageComputePercent: number | null;
  usageCopyPercent: number | null;
  usageVideoPercent: number | null;
  vramUsedBytes: number | null;
  vramTotalBytes: number | null;
  sharedUsedBytes: number | null;
  sharedTotalBytes: number | null;
  temperatureC: number | null;
  hotspotC: number | null;
  coreClockMhz: number | null;
  memoryClockMhz: number | null;
  powerW: number | null;
  fanPercent: number | null;
  fanRpm: number | null;
  thermalThrottling: boolean | null;
  sensorSource: string | null;
}

export interface GpuTelemetry {
  usage: number | null;
  primary: number | null;
  adapters: GpuAdapterTelemetry[];
}

// -- Disk --------------------------------------------------------------------------------------
export interface DiskActivity {
  number: number | null;
  readBytesPerSec: number;
  writeBytesPerSec: number;
  activePercent: number;
  responseMs: number;
  readResponseMs: number;
  writeResponseMs: number;
  queueLength: number;
  readIops: number;
  writeIops: number;
}

export interface PartitionTelemetry {
  drive: string;
  label: string;
  fileSystem: string;
  totalBytes: number;
  usedBytes: number;
  freeBytes: number;
}

export interface DiskEntry {
  number: number;
  model: string;
  mediaType: "SSD" | "HDD" | "Unknown";
  busType: string;
  capacityBytes: number;
  driveLetters: string[];
  activity: DiskActivity | null;
  partitions: PartitionTelemetry[];
  usedBytes: number;
  freeBytes: number;
  temperatureC: number | null;
}

export interface DiskTelemetry {
  total: DiskActivity | null;
  disks: DiskEntry[];
  otherVolumes: PartitionTelemetry[];
}

// -- Network -----------------------------------------------------------------------------------
export interface AdapterInfo {
  id: number;
  name: string;
  description: string;
  kind: "Ethernet" | "Wi-Fi" | "Other";
  connected: boolean;
  linkSpeedBps: number | null;
  rxBytes: number;
  txBytes: number;
  rxPackets: number;
  txPackets: number;
  rxErrors: number;
  txErrors: number;
  rxDiscards: number;
  txDiscards: number;
}

export interface NetworkTelemetry {
  downloadBytesPerSec: number | null;
  uploadBytesPerSec: number | null;
  activeAdapter: AdapterInfo | null;
  adapters: AdapterInfo[];
  sessionDownloadedBytes: number;
  sessionUploadedBytes: number;
  linkUtilizationPercent: number | null;
}

// -- Thermal -----------------------------------------------------------------------------------
export interface SensorTelemetry {
  id: string;
  label: string;
  kind: "cpu" | "gpu" | "storage" | "acpi-zone";
  source: string;
  note: string | null;
  celsius: number | null;
  warnC: number | null;
  criticalC: number | null;
}

export interface UnavailableSensor {
  kind: string;
  label: string;
  reason: string;
}

export interface ThermalTelemetry {
  sensors: SensorTelemetry[];
  unavailable: UnavailableSensor[];
  fans: { label: string; rpm: number | null; percent: number | null }[];
}

// -- Strain ------------------------------------------------------------------------------------
export type StrainClass = "healthy" | "moderate" | "high" | "critical";

export interface StrainComponent {
  id: string;
  label: string;
  weight: number;
  valuePercent: number;
  contribution: number;
  sharePercent: number;
}

export interface ContextPressure {
  id: string;
  label: string;
  score: number | null;
  detail: string;
  inStrainScore: boolean;
}

export interface Bottleneck {
  resource: string;
  label: string;
  pressure: number;
  severity: Severity;
  expectedWorkload: boolean;
  summary: string;
  evidence: string[];
  recommendation: string | null;
}

export interface StrainTelemetry {
  score: number;
  classification: StrainClass;
  components: StrainComponent[];
  context: ContextPressure[];
  primaryResource: string | null;
  secondaryResources: string[];
  bottleneck: Bottleneck | null;
  elevatedSeconds: number;
  elevatedStreakSeconds: number;
  explanation: string;
}

// -- Processes ---------------------------------------------------------------------------------
export interface ProcessShare {
  pid: number;
  name: string;
  value: number;
  sharePercent: number | null;
}

export interface ProcessDistribution {
  cpu: ProcessShare[];
  memory: ProcessShare[];
  gpu: ProcessShare[] | null;
  disk: ProcessShare[];
  network: ProcessShare[] | null;
}

// -- Statistics --------------------------------------------------------------------------------
export interface MetricStats {
  current: number | null;
  min: number | null;
  max: number | null;
  avg: number | null;
  peakTimestampMs: number | null;
  samples: number;
  trend: "rising" | "falling" | "steady" | null;
}

// -- Snapshot ----------------------------------------------------------------------------------
export interface TelemetrySnapshot {
  timestampMs: number;
  sessionId: number | null;
  sessionStartedMs: number;
  cpu: CpuTelemetry;
  memory: MemoryTelemetry;
  gpu: GpuTelemetry;
  disk: DiskTelemetry;
  network: NetworkTelemetry;
  battery: BatteryStatus;
  thermal: ThermalTelemetry;
  strain: StrainTelemetry;
  processes: ProcessDistribution;
  foregroundProcess: string | null;
  eventRevision: number;
  ready: boolean;
  metrics: Record<string, number | null>;
  sessionStats: Record<string, MetricStats>;
}

// -- History -----------------------------------------------------------------------------------
export interface HistoryResponse {
  range: RangeId;
  resolutionSecs: number;
  timestampsMs: number[];
  series: Record<string, (number | null)[]>;
  stats: Record<string, MetricStats>;
  source: "memory" | "database" | "memory+database";
}

// -- Events, sessions, insights ----------------------------------------------------------------
export interface TelemetryEvent {
  id: number;
  kind: string;
  severity: Severity;
  metric: string;
  title: string;
  detail: string;
  timestampMs: number;
  endedMs: number | null;
  sessionId: number | null;
}

export interface SessionSummary {
  samples: number;
  cpuAvg: number | null;
  cpuMax: number | null;
  memoryAvg: number | null;
  memoryMax: number | null;
  gpuAvg: number | null;
  gpuMax: number | null;
  strainAvg: number | null;
  strainMax: number | null;
  elevatedSeconds: number;
  diskActiveAvg: number | null;
  diskResponseMaxMs: number | null;
  downloadedBytes: number;
  uploadedBytes: number;
  warningEvents: number;
  criticalEvents: number;
}

export interface SessionRecord {
  id: number;
  startedMs: number;
  endedMs: number;
  summary: SessionSummary;
  current: boolean;
}

export interface Insight {
  id: string;
  severity: Severity;
  resource: string;
  title: string;
  explanation: string;
  recommendation: string | null;
  actionRoute: string | null;
}

export interface Correlation {
  a: string;
  b: string;
  coefficient: number;
  samples: number;
  description: string;
}

export interface NvmeHealth {
  temperatureC: number | null;
  criticalWarning: number;
  availableSparePercent: number;
  percentageUsed: number;
  powerOnHours: number | null;
  unsafeShutdowns: number | null;
  mediaErrors: number | null;
  dataReadBytes: number | null;
  dataWrittenBytes: number | null;
}

export interface DriveHealth {
  number: number;
  model: string;
  healthStatus: string | null;
  operationalStatus: string | null;
  temperatureC: number | null;
  wearPercent: number | null;
  powerOnHours: number | null;
  readErrors: number | null;
  writeErrors: number | null;
  nvme: NvmeHealth | null;
  source: string;
}

export interface EventThresholds {
  cpuPercent: number;
  cpuSeconds: number;
  memoryPercent: number;
  memorySeconds: number;
  gpuPercent: number;
  gpuSeconds: number;
  gpuTempC: number;
  cpuTempC: number;
  driveTempC: number;
  diskResponseMs: number;
  diskSeconds: number;
  strainCriticalSeconds: number;
  batteryLowPercent: number;
  instantThresholds: boolean;
}
