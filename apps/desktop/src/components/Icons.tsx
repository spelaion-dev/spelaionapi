// The app's one icon set, Lucide (`lucide-react`, ISC), behind one component
// (docs/ui-guidelines.md, "Icons"): named by what an icon means here, never imported from
// `lucide-react` in a component. Its size comes from the `--icon-*` tokens through a class, never
// from a number written here; it is drawn in `currentColor` and hidden from assistive technology
// (the control around it carries the name). Only the icons listed here reach the bundle.
import {
  ArrowDown,
  ArrowUp,
  BookmarkPlus,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  CircleAlert,
  Copy,
  Download,
  Ellipsis,
  FileJson,
  FileUp,
  FileWarning,
  Folder,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  Globe,
  GripVertical,
  History,
  type LucideIcon,
  Minus,
  PanelLeftClose,
  Pencil,
  Pin,
  Plug,
  Plus,
  RefreshCw,
  Search,
  Send,
  Settings,
  ShieldCheck,
  Square,
  Trash2,
  X,
} from "lucide-react";

const ICONS = {
  agents: Plug,
  add: Plus,
  addFolder: FolderPlus,
  /** Which way a column is sorted. */
  ascending: ArrowUp,
  descending: ArrowDown,
  broken: FileWarning,
  chevronClosed: ChevronRight,
  chevronOpen: ChevronDown,
  chooseFile: FileUp,
  chosen: Check,
  clear: Trash2,
  close: X,
  environment: Globe,
  copy: Copy,
  edit: Pencil,
  error: CircleAlert,
  example: BookmarkPlus,
  pin: Pin,
  folder: Folder,
  folderOpen: FolderOpen,
  /** An environment that asks before a send. */
  guarded: ShieldCheck,
  /** A team's folder, of a repository. */
  team: FolderGit2,
  history: History,
  hideSidePanel: PanelLeftClose,
  more: Ellipsis,
  move: GripVertical,
  /** From one answer to the one after or before it, and not down or up a list. */
  newer: ChevronRight,
  older: ChevronLeft,
  next: ChevronDown,
  previous: ChevronUp,
  refresh: RefreshCw,
  remove: X,
  request: FileJson,
  requests: Send,
  save: Download,
  search: Search,
  settings: Settings,
  // The window's own buttons, in the title bar.
  windowMinimize: Minus,
  windowMaximize: Square,
  windowRestore: Copy,
} as const satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof ICONS;

/** `md` is 16px (everywhere), `lg` 20px (the activity bar), `xl` 24px (an empty state). */
export type IconSize = "md" | "lg" | "xl";

function sizeClass(size: IconSize): string {
  switch (size) {
    case "md":
      return "icon";
    case "lg":
      return "icon icon-lg";
    case "xl":
      return "icon icon-xl";
    default: {
      const unknown: never = size;
      return unknown;
    }
  }
}

export function Icon({ name, size = "md" }: { name: IconName; size?: IconSize }) {
  const Drawn = ICONS[name];
  return <Drawn className={sizeClass(size)} aria-hidden="true" focusable="false" />;
}
