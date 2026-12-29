/**
 * TypeScript declarations for zero-dependency Plugin API v3 BlockNode builders (`./blocks.js`).
 */
import type {
  BannerTone,
  BlockNode,
  ChartKind,
  ChartSeries,
  ChecklistItem,
  CurtainOpeningKind,
  CurvePoint,
  DropdownOption,
  FooterButton,
  HeaderConnectionInfo,
  HeaderMetricItem,
  HeaderStatusItem,
  InputFieldKind,
  Json,
  ModeBlockOption,
  ModeCardVariant,
  ModeHeaderSwitch,
  ReadingBlockItem,
  SegmentedOption,
  SwitchBlockItem,
  WizardStep,
} from './index.js';

export declare const blocks: {
  header(opts: {
    blockId: string;
    title: string;
    subtitle?: string;
    artwork?: string;
    badge?: string;
    connection?: HeaderConnectionInfo;
    metrics?: HeaderMetricItem[];
    status?: HeaderStatusItem[];
  }): Extract<BlockNode, { type: 'header' }>;

  section(opts: {
    blockId: string;
    title: string;
  }): Extract<BlockNode, { type: 'section' }>;

  powerCard(opts: {
    blockId: string;
    label: string;
    prop?: string;
    on: boolean;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'power-card' }>;

  switches(opts: {
    blockId: string;
    title?: string;
    items: SwitchBlockItem[];
  }): Extract<BlockNode, { type: 'switches' }>;

  modeCard(opts: {
    blockId: string;
    title: string;
    subtitle?: string;
    prop?: string;
    selected: Json;
    options: ModeBlockOption[];
    variant?: ModeCardVariant;
    headerSwitch?: ModeHeaderSwitch;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'mode-card' }>;

  segmented(opts: {
    blockId: string;
    title?: string;
    prop?: string;
    selected: string;
    options: SegmentedOption[];
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'segmented' }>;

  slider(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    unit?: string;
    decimals?: number;
    discrete?: boolean;
    valueLabels?: string[];
    footerSwitch?: SwitchBlockItem;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'slider' }>;

  stepper(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    unit?: string;
    decimals?: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'stepper' }>;

  brightness(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'brightness' }>;

  colorTemp(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'color-temp' }>;

  curtain(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    opening: CurtainOpeningKind;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'curtain' }>;

  curve(opts: {
    blockId: string;
    title: string;
    points: CurvePoint[];
    xLabel: string;
    yLabel: string;
    xMin: number;
    xMax: number;
    yMin: number;
    yMax: number;
    yStep?: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'curve' }>;

  color(opts: {
    blockId: string;
    title: string;
    prop?: string;
    hex?: string | null;
    colors?: string[];
    minColors?: number;
    maxColors?: number;
    presets?: string[];
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'color' }>;

  readings(opts: {
    blockId: string;
    title?: string;
    items: ReadingBlockItem[];
  }): Extract<BlockNode, { type: 'readings' }>;

  dropdown(opts: {
    blockId: string;
    title: string;
    prop?: string;
    selected: string | null;
    options: DropdownOption[];
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'dropdown' }>;

  input(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: string;
    placeholder?: string;
    inputKind: InputFieldKind;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'input' }>;

  actionFooter(opts: {
    blockId: string;
    primary: FooterButton;
    secondary?: FooterButton;
  }): Extract<BlockNode, { type: 'action-footer' }>;

  chart(opts: {
    blockId: string;
    title: string;
    chartKind: ChartKind;
    unit?: string;
    xLabels: string[];
    series: ChartSeries[];
  }): Extract<BlockNode, { type: 'chart' }>;

  wizard(opts: {
    blockId: string;
    title: string;
    stepIndex: number;
    steps: WizardStep[];
    qrPayload?: string;
    canBack: boolean;
    canNext: boolean;
    nextLabel?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'wizard' }>;

  checklist(opts: {
    blockId: string;
    title: string;
    searchable: boolean;
    items: ChecklistItem[];
    submitLabel?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'checklist' }>;

  filePicker(opts: {
    blockId: string;
    title: string;
    description?: string;
    accept: string[];
    maxBytes: number;
    selectedName?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'file-picker' }>;

  banner(opts: {
    blockId: string;
    tone: BannerTone;
    title: string;
    message: string;
    actionLabel?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'banner' }>;

  progress(opts: {
    blockId: string;
    title: string;
    value: number | null;
    max: number;
    indeterminate: boolean;
    detail?: string;
  }): Extract<BlockNode, { type: 'progress' }>;
};
