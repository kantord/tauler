// What a layout file can use without importing it, plus the modules tauler itself
// provides. Written by hand; `declares_every_global_a_layout_file_has` in `src/jsx.rs`
// fails when a global is missing here. The `@ui/*` modules are generated from the
// components (`tauler_core::typescript`).

/** Anything that can stand between two tags. `false`, `null` and `undefined` draw nothing. */
type TaulerNode = any;

/** The pointer a handler receives, relative to the element, in CSS pixels. */
interface TaulerPointer {
  /** Offset from the element's left edge. Negative or past `width` while dragging outside it. */
  x: number;
  /** Offset from the element's top edge. */
  y: number;
  /** Where the button went down. */
  press_x: number;
  press_y: number;
  /** The element's size. */
  width: number;
  height: number;
  /** Bitmask of held buttons: 1 primary, 2 secondary, 4 middle. */
  buttons?: number;
}

/** An event for a program, made by `dispatch.name(data)`. */
interface TaulerEvent {
  channel: string;
  event: { type: string; [field: string]: any };
}

/** What a handler may return: the events to send, if any. */
type TaulerEvents = TaulerEvent | TaulerEvent[] | null | undefined | void;

/** Events to send, or a function that receives the pointer and may return some. */
type TaulerHandler = TaulerEvent[] | ((pointer: TaulerPointer) => TaulerEvents);

/** Builds events for one program: `dispatch.set_volume({ value: 40 })`. */
interface TaulerDispatch {
  [event: string]: (data?: object) => TaulerEvent;
}

interface TaulerElementProps {
  id?: string;
  /** Tailwind classes. */
  class?: string | false | null;
  style?: { [property: string]: string | number | null | undefined };
  /** Runs on a press of any mouse button. */
  on_click?: TaulerHandler;
  /** Runs on a press and on every movement until release. */
  on_drag?: TaulerHandler;
  /** What a screen reader takes the element for. `"button"` makes it one. */
  role?: string;
  title?: string;
  alt?: string;
  children?: TaulerNode;
}

interface TaulerImageProps extends TaulerElementProps {
  /** A path, a URL or a `tauler:` name such as `tauler:root-bg`. */
  src: string;
  width?: number;
  height?: number;
}

interface TaulerPanelProps {
  /** Names the surface. */
  id: string;
  /** The screen edge to stick to. Without one the panel floats at `x`, `y`. */
  anchor?: "left" | "right" | "top" | "bottom";
  /** Whole logical pixels. */
  width: number;
  /** Whole logical pixels. */
  height: number;
  x?: number;
  y?: number;
  /** Stack above other windows. */
  above?: boolean;
  /** The screen to place it on, such as `"DP-2"`. The primary screen without one. */
  output?: string;
  children?: TaulerNode;
}

interface TaulerWallpaperProps {
  /** Names the surface. */
  id: string;
  /** The screen to paint, such as `"DP-2"`. The primary screen without one. */
  output?: string;
  children?: TaulerNode;
}

declare namespace JSX {
  type Element = any;
  type ElementType = any;
  interface ElementChildrenAttribute {
    children: {};
  }
  interface IntrinsicAttributes {
    /** Which thing this element is among its siblings. Names a local store. */
    key?: any;
  }
  // A component written without types has props of type `any`, and nothing says which
  // of them it can do without. Those count as optional.
  type LibraryManagedAttributes<Component, Props> = Props extends object
    ? { [K in keyof Props as 0 extends 1 & Props[K] ? never : K]: Props[K] } & {
        [K in keyof Props as 0 extends 1 & Props[K] ? K : never]?: Props[K];
      }
    : Props;
  interface IntrinsicElements {
    root: { children?: TaulerNode };
    panel: TaulerPanelProps;
    wallpaper: TaulerWallpaperProps;
    img: TaulerImageProps;
    [tag: string]: TaulerElementProps;
  }
}

/** Facts about the primary screen and the theme. */
declare const ctx: {
  /** Logical pixels. */
  screen_width: number;
  /** Logical pixels. */
  screen_height: number;
  /** The primary screen's name. */
  output: string;
  dpi: number;
  theme: { name: string; mode: string; colors: { [token: string]: string } };
};

/** Your home directory. */
declare const HOME: string;

declare function h(type: any, props?: any, ...children: any[]): TaulerNode;
declare const Fragment: any;

/** Runs a program and returns its last line of output, parsed as JSON. `null` until it prints one. */
declare function useJSONStream(bin: string, script?: string): any;
/** Runs a program and returns its last line of output. Empty until it prints one. */
declare function useStringStream(bin: string, script?: string): string;
/** Runs a program and returns what sends events to it. */
declare function useDispatch(bin: string, props?: object): TaulerDispatch;
/** Runs a program and returns its state and what sends events to it. */
declare function useService(bin: string, props?: object): [any, TaulerDispatch];
/** @deprecated Use `useDispatch`. */
declare function useEvents(bin: string, props?: object): TaulerDispatch;

/** Splits the screen between `<Panel>`s, and tells i3 the gaps through `module`. */
declare function I3Layout(props: { module?: string; children?: TaulerNode }): TaulerNode;
/** A panel along one screen edge. Only works inside `<I3Layout>`. */
declare function Panel(props: {
  /** Names the surface. */
  id: string;
  anchor: "left" | "right" | "top" | "bottom";
  /** Thickness in logical pixels. The other axis fills what is left. */
  size: number;
  /** The screen to place it on, such as `"DP-2"`. The primary screen without one. */
  output?: string;
  children?: TaulerNode;
}): TaulerNode;
/** Draws a frame around the tiled windows. The last child of `<I3Layout>`. */
declare function Workspaces(props: { children: (Contents: any) => TaulerNode }): TaulerNode;
/** Stands for the tiled windows inside `<Workspaces>`. */
declare function Contents(props: TaulerElementProps): TaulerNode;
/** @deprecated Use `useService`. */
declare function Module(props: {
  bin: string;
  children?: (state: any, dispatch: TaulerDispatch) => TaulerNode;
  [prop: string]: any;
}): TaulerNode;

/** A drawing made with d3. */
declare function D3Figure(props: {
  /** Must change whenever the drawing should. Anything JSON can hold. */
  key: any;
  width: number;
  height: number;
  draw: (svg: any, d3: any, figure: { name: string }) => void;
}): TaulerNode;

/** A theme colour as a CSS value, at an optional alpha from 0 to 1. */
declare function themeColor(token: string, alpha?: number): string;
/** How much room one line of text takes, in logical pixels. */
declare function measureText(
  text: string,
  options: {
    /** A CSS `font-family` list. */
    family: string;
    size: number;
    /** 1 to 1000; 400 without one. */
    weight?: number;
    style?: "normal" | "italic" | "oblique";
  },
): { width: number; ascent: number; descent: number };

interface TaulerReconciler {
  readonly __taulerReconciler: unique symbol;
}

/** Defines a Unit: a component whose Items tauler makes true in the world. */
declare function unit(spec: {
  /** Names an Item. */
  key: (item: any) => any;
  /** What is compared to decide whether an Item changed. */
  value: (item: any) => any;
  reconciler: TaulerReconciler;
  /** Milliseconds between Sweeps; 5000 without one. */
  refreshInterval?: number;
  enter?: (items: any[]) => void;
  enterOne?: (item: any) => void;
  update?: (pairs: any[]) => void;
  updateOne?: (item: any, old: any) => void;
  exit?: (items: any[]) => void;
  exitOne?: (item: any) => void;
}): (props: any) => TaulerNode;
/** Tracks Items by looking at the world: `observe` returns what it holds now. */
declare function optativeSet(options: { observe: () => any[] }): TaulerReconciler;
/** Tracks Items in a file, for when there is nothing to look at. */
declare function optativeJsonSet(options: { file: string }): TaulerReconciler;
/** Defines a component that keeps one file's content as `render` returns it. */
declare function ConfigFile(options: {
  /** A leading `~/` is your home directory. */
  path: string;
  render: () => string;
  /** Runs after every write. */
  apply?: (path: string, text: string) => void;
  /** An octal permission such as `"600"`. */
  mode?: string;
}): (props: {}) => TaulerNode;

// Only in a Unit's hooks and `observe`, and in what `ConfigFile` calls.

/** Runs a shell command and returns its output. Values are quoted. Only in a Unit. */
declare function sh(command: TemplateStringsArray, ...values: any[]): string;
/** Reads a file. Only in a Unit. */
declare function read(path: string): string;
/** Names the files in a directory. Only in a Unit. */
declare function ls(dir: string): string[];
/** Whether a path exists. Only in a Unit. */
declare function exists(path: string): boolean;
/** The SHA-256 of a text, in hex. Only in a Unit. */
declare function hash(text: string): string;

/** Writes a warning to tauler's log. */
declare function warn(message: string): void;
/** Fills a minijinja template. */
declare function renderTemplate(template: string, data: any): string;
/** A flat list of the elements in `children`, without the empty ones. */
declare function flattenChildren(children: TaulerNode): any[];
/** Groups `items` by `key`, folding each group with `combine`. */
declare function collate<Item, Key, Group>(
  items: Iterable<Item>,
  key: (item: Item) => Key,
  combine: (group: Group | undefined, item: Item) => Group,
): Map<Key, Group>;

interface ImportMeta {
  /** The directory of this file. */
  dirname?: string;
  /** The path of this file. */
  filename?: string;
  /** The path of this file as a `file://` URL. */
  url?: string;
}

declare module "tauler" {
  /** Keeps state. `defaults` holds only JSON. Must be the whole value of a `const`. */
  export function store<State extends object>(defaults: State): State;
}
declare module "d3";
declare module "@gh/*";
declare module "*.schema.yaml";
