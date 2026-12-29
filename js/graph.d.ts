import type { Exploration, Model } from './model.js';
export type Scalar = string | number | boolean;
export interface Transition {
    target: string;
    guard?: string;
    effect?: string[];
    say?: string;
    starts?: Starts;
}
export interface Starts {
    flow: string;
    given?: Record<string, string | number | boolean>;
}
export type TransitionSpec = string | Transition | Array<string | Transition>;
export interface State {
    title?: string;
    description?: string;
    type?: string;
    invoke?: {
        action?: string;
        flow?: string;
        external?: string;
    };
    on?: Record<string, TransitionSpec>;
    always?: Transition[];
    redirect?: string;
    code?: string;
    carries?: string[];
    leavesPage?: boolean;
    by?: 'human' | 'ai' | 'agent' | 'ci';
    goal?: boolean;
    includes?: string[];
    response?: Record<string, unknown>;
    states?: unknown;
    source?: string;
}
export interface ContextVar {
    values: Scalar[];
    initial: 'any' | Scalar;
    say?: Record<string, string>;
}
export interface Effect {
    /** Values the variables are given; `row.<field>` is a field of the row pressed, which the checker lets be any value of the variable. */
    set?: Record<string, Scalar>;
    havoc?: string[];
}
export interface Decision {
    question: string;
    recommend: string;
    affects: string[];
}
export interface Flow {
    id: string;
    title?: string;
    status?: string;
    summary?: string;
    decisions?: Record<string, Decision>;
    context: Record<string, ContextVar>;
    guards: Record<string, string>;
    effects: Record<string, Effect>;
    initial: string;
    states: Record<string, State>;
    assertions?: Array<{
        id: string;
        never: string;
        say?: string;
    }>;
    main?: string[] | {
        given?: Record<string, Scalar>;
        events: string[];
    };
    scope?: {
        shows?: string;
        world?: 'open' | 'closed';
        outOfView?: string[];
    };
    domain?: string;
}
export interface Label {
    key?: string;
    params?: Record<string, string>;
    labelledBy?: string;
    literal?: string;
    oneOf?: string[];
}
export interface UiNode {
    type: string;
    component?: string;
    role?: string;
    native?: 'date' | 'time' | 'datetime-local' | 'month' | 'week' | 'file' | 'color' | 'summary';
    intent?: string;
    name?: Label;
    text?: Label;
    in?: string[];
    unless?: string[];
    when?: string;
    disabledIn?: string[];
    disabledWhen?: string;
    emits?: string;
    initialFocus?: string;
    /** `true`: wherever a focus rule gives this node the focus, it takes it only where the focus is on nothing or on this graph's own screen; where an element of another's screen holds it, such as the product's a guide is drawn beside, the focus stays there (SPEC.md §4, a node that yields to the focus another screen placed). */
    yieldsFocus?: true;
    /** Drawn once per item of this data: once per row the samples give it, else once. */
    repeat?: string;
    frame?: string;
    value?: Label;
    holds?: string;
    /** Whether it is checked: an expression over the context (on a repeat node, also over its row, `row.<field>`), or true or false. */
    checked?: boolean | string;
    script?: 'optional' | 'actions';
    source?: string;
    /** How the node looks, never all it says (SPEC.md §4): a fixed tone, or each tone with the expression over the context under which the node takes it; the first that holds wins. */
    tone?: Tone | Partial<Record<Tone, string>>;
    duringStep?: boolean;
    /** On a field: the states where it is shown read-only, keeping its value and its focus and taking no input (SPEC.md §4). */
    readOnlyIn?: string[];
    /** On a dialog: false where it leaves the page behind it as it is; every other dialog is modal (SPEC.md §4). */
    modal?: boolean;
    /** On a node that sends an event: the node that has focus when this node was pressed and the state the flow lands in no longer draws it, or a list of targets of which the first drawn has it (SPEC.md §4, a pressed node that is gone). */
    whenGone?: FocusTarget | FocusTarget[];
    /** On a node that sends an event: the node that has focus when this node was pressed and the state the flow lands in still draws it, such as the first row a load-more added, or a list of targets of which the first drawn has it (SPEC.md §4, a pressed node that stays). */
    whenStays?: FocusTarget | FocusTarget[];
}
/** Where the focus goes (SPEC.md §4): a node; the first row of a repeat node that the step that led here added; or, in a node that holds another flow's screen, the node that flow gives the focus to as that screen opens. */
export type FocusTarget = string | { node: string; row: 'firstAdded' } | { node: string; drawn: 'initialFocus' };
/** The tones a node may take (SPEC.md §4). */
export type Tone = 'neutral' | 'info' | 'success' | 'warning' | 'danger';
/** One item of a repeat's data in the samples: its fields and their values (SPEC.md §4). */
export type SampleRow = Record<string, Scalar>;
export interface UiEdge {
    labelledBy?: [string, string];
    triggers?: [string, string];
    returnsFocus?: [string, string | string[]];
    /** On a returnsFocus: the node that has focus when the dialog closes and the node returnsFocus names is no longer drawn, where the new state draws it, or a list of nodes of which the first so drawn has it (SPEC.md §4, each dialog's own node where its opener is gone). */
    whenGone?: FocusTarget | FocusTarget[];
}
export declare const OPENER = "opener";
export declare const CHECKABLE: readonly ['checkbox', 'menuitemcheckbox', 'menuitemradio', 'option', 'radio', 'switch'];
export declare const isDialog: (n: UiNode | undefined) => boolean;
/** A dialog that makes the rest of the page absent while it is shown: every dialog but one that says `modal: false` (SPEC.md §4). */
export declare const isModal: (n: UiNode | undefined) => boolean;
/** A graph's modal dialogs and the nodes outside them (SPEC.md §4, A modal dialog). */
export interface ModalDialogs {
    /** The modal dialogs, in the order of ui.yaml. */
    dialogs: string[];
    /** Each node that some situation shows with no modal dialog shown: the nodes a modal dialog makes absent where it is shown. */
    outside: string[];
}
/**
 * A graph's modal dialogs and the nodes outside them, over the situations of `ex` (an exploration of `m`) where it is
 * given, else over every situation the flow reaches, as `check` reads it.
 */
export declare function modalDialogs(g: Graph, m: Model, ex?: Exploration | null): ModalDialogs;
/**
 * The modal dialog a situation shows (the first in ui.yaml), and the nodes of `modal.outside` it makes absent there:
 * those the state shows by `in` and `unless`. Null where the situation shows no modal dialog.
 */
export declare function modalAbsent(g: Graph, m: Model, modal: ModalDialogs, state: string, ctx: Scalar[]): { dialog: string; absent: string[] } | null;
export interface Ui {
    absent?: boolean;
    id: string;
    catalog: string;
    kit?: string;
    /** A sample value for each catalog parameter, or, under a repeat's data (`question.options`), its rows: each a map of the fields its nodes read as `row.<field>`. */
    samples: Record<string, string | SampleRow[]>;
    nodes: Record<string, UiNode>;
    locales?: string[];
    changes?: {
        key: string;
        missing?: undefined;
    } | {
        missing: string;
        key?: undefined;
    };
    task?: {
        key: string;
    };
    /** By state: the node that has focus once a step has led into it, or a list of nodes of which the first the state draws has it (SPEC.md §4). */
    focus?: Record<string, FocusTarget | FocusTarget[]>;
    edges?: UiEdge[];
}
export interface Graph {
    dir: string;
    flow: Flow;
    ui: Ui;
    catalog: Record<string, string>;
    /** The language of `catalog`, whose plural rules its messages read: left out for the catalog ui.yaml names, whose file is named by its locale; given where a caller lends the graph another locale's catalog. */
    locale?: string;
}
export interface ErrorPlace {
    file: string;
    path?: string[];
    line?: number;
    column?: number;
}
export declare class GraphError extends Error {
    readonly place: ErrorPlace | undefined;
    constructor(message: string, place?: ErrorPlace);
}
export declare function placed<E>(err: E, place: ErrorPlace): E;
export declare function transitionPath(state: string, st: State, event: string | null, i: number): string[];
export declare function humanize(id: string): string;
export declare function titleOf(flow: Flow, state: string): string;
export declare function shownIn(n: UiNode, state: string): boolean;
export type Sensitivity = 'credential' | 'personal' | 'internal';
export declare function maskedNodes(g: Graph, mask?: readonly Sensitivity[]): string[];
/**
 * What a catalog key's message shows with the values a walk has (SPEC.md §4, Catalog), read as ICU MessageFormat:
 * a string where every argument it shows has a value, else a RegExp that each form it may take matches (a plural or a
 * select whose value is not given, any of its cases; a number not given, a plural's or a `number` argument's, any
 * number; any other value not given, any text); null where the catalog has no such message. `locale`, whose plural rules it reads, is `g.locale`, else the name of the catalog's file.
 */
/** A scenario's `then` (SPEC.md §7): for each effect, a list of entries read in order, or one entry that holds every time. */
export type ScenarioThen = Record<string, Array<Record<string, Scalar | null>> | Record<string, Scalar | null>>;
/** The entry of a scenario's `then` for the time a walk applies `effect` after `before` times: a list's next entry, none once it has run out, or the one entry that holds every time. */
export declare function thenEntry(then: ScenarioThen | undefined | null, effect: string, before: number): Record<string, Scalar | null> | null;
/** Every entry a scenario's `then` gives an effect, in order. */
export declare function thenEntries(then: ScenarioThen | undefined | null, effect: string): Array<Record<string, Scalar | null>>;
/** What a scenario's `then` names that the graph's flow does not have: an effect, a variable the effect's havoc does not list, a value the variable does not have. Its shape is the binding schema's to say. */
export declare function thenProblems(g: Graph, then: ScenarioThen): Array<{ path: string[]; message: string }>;
export declare function catalogWords(g: Graph, key: string, values?: Readonly<Record<string, Scalar>>, locale?: string): string | RegExp | null;
/** The node that has focus after a move, and which part of ui.yaml gives it: `returnsFocus` (the node it names, or its edge's `whenGone` where that node is gone) from the dialog that closes, the `initialFocus` of the page that opens, or `focus`: `focus.<state>` (the first of its list drawn), or, from the node pressed, that node's own `whenGone` where the move took it away. */
export interface FocusAfter {
    node: string;
    by: 'returnsFocus' | 'initialFocus' | 'focus';
    /** The dialog that closed, the page that opened, or, by `focus`, the node pressed whose own `whenGone` or `whenStays` gave the focus. */
    from?: string;
    /** `firstAdded`: the first row of the node, a repeat node, that the step that led here added. */
    row?: 'firstAdded';
    /** `initialFocus`: in the node, which holds another flow's screen, the node that flow gives the focus to as that screen opens. */
    drawn?: 'initialFocus';
    /** The node says `yieldsFocus`: it has the focus only where, as the flow lands, the focus is on nothing or on this graph's own screen; elsewhere the focus stays on the element of another's screen that holds it. */
    yields?: true;
}
/** `gone`: the nodes the walk found not drawn in `to` though `to` shows them by their `in` and `unless`. `absent`: the same of `from`, such as a dialog whose `when` did not hold there: it was not open, so it does not close on the move. */
export declare function focusAfter(ui: Ui, from: string | null, to: string, pressed?: string, gone?: readonly string[], absent?: readonly string[]): FocusAfter | null;
export declare function alternatives(spec: TransitionSpec): Transition[];
export declare function load(dir: string, read?: (file: string) => string, exists?: (file: string) => boolean): Graph;
