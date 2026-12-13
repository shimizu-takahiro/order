import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { tick, untrack } from 'svelte';
import * as intake from './intake';
import { decodeCatalog, decodeTest, decodeCommandTest, type Catalog } from './launcher-types.ts';
import { SearchFeed, type SearchScope, type SearchView } from './search-feed';
import { TaskFeed, type TaskGeneration } from './task-feed';
import type { WireCatalog, CommandTestDraft as WireCommandTestDraft, ChatBarChanged, ChatBarOpened, Hidden, SearchBatch, SettingsTestDraft as WireSettingsTestDraft, TaskRow, Timing } from './types';
import type { LauncherElements } from './launcher-elements.svelte.ts';
import type { TestDraft } from './launcher-model';

// Text that can be selected (errors, previews or code) is outside the drag handle.
const NO_DRAG = 'button,textarea,input,select,summary,a,[role=option],.error,.attachment-preview,.open-target,.draft-detail,.recoveries,.elicitation,.conversation-approval,.execution-fields,.execution-review,.execution-status,pre';

type SessionPort = {
  beforeSummon: (epoch: number) => void;
  afterSummon: (epoch: number, restore: boolean) => void;
  hidden: (payload: Hidden) => void;
  dismissalRefused: () => void;
  clearEscape: () => void;
  mayDismissOnBlur: () => boolean;
  resetPosition: () => void;
  paintedFocus: () => boolean;
  taskRows: (rows: TaskRow[]) => void;
  searchView: (view: SearchView | null) => void;
  feedScope: () => { tasks: Parameters<TaskFeed['setScope']>[0]; search: SearchScope | null };
  queueTest: (payload: TestDraft) => void;
  conversationOpened: (payload: ChatBarOpened) => void;
  focusConversation: () => void;
  refreshConversation: (epoch: number) => void;
  applyCatalog: (catalog: Catalog) => void;
  focusEditor: () => void;
  startActivity: () => Promise<void>;
  dispose: () => void;
};

export class LauncherSession {
  epoch = $state(0);
  phase = $state<'hidden' | 'early-input' | 'visible'>('hidden');
  get visible() { return this.phase === 'visible'; }
  get earlyInput() { return this.phase === 'early-input'; }
  private dismissingEpoch = $state<number>();
  get pickerReady() { return this.visible && this.dismissingEpoch !== this.epoch; }
  dim = $state(false);
  debug = $state(false);
  timing = $state.raw<Timing | null>(null);
  error = $state('');
  clicked: { x: number; y: number } | null = null;
  dragOver = $state(false);
  blurGeneration = 0;
  taskLoading = $state(false);
  listError = $state('');

  constructor(private elements: LauncherElements, private port: SessionPort) {}
  taskFeed = new TaskFeed(
    (request) => invoke<TaskRow[]>('list_tasks', { ...request }),
    (request) => invoke('release_tasks', { ...request }),
    ({ loading, rows, error }) => {
      this.taskLoading = loading;
      this.listError = error ?? '';
      if (rows) this.port.taskRows(rows);
    },
  );
  searchFeed = new SearchFeed(
    (request) => invoke('start_search', { request }),
    (request) => invoke('cancel_search', { ...request }),
    (view) => this.port.searchView(view),
  );

  onFocus = () => {
    this.blurGeneration++;
    this.dim = false;
  };

  onBlur = (native = false) => {
    const gen = ++this.blurGeneration;
    if (!this.visible) return;
    // An Escape pressed before focus left must not hide the launcher on a later keyup.
    this.port.clearEscape();
    this.dim = true;
    const check = async () => {
      if (gen !== this.blurGeneration || !this.visible || (!native && document.hasFocus())) return;
      if (await invoke<boolean>('button_held')) {
        setTimeout(check, 30);
        return;
      }
      if (gen !== this.blurGeneration || !this.visible || (!native && document.hasFocus()) ||
          this.dragOver || !this.port.mayDismissOnBlur()) return;
      await this.dismiss(true);
    };
    setTimeout(() => void check().catch((e) => (this.error = String(e))), 30);
  };

  async dismiss(blur = false) {
    const epoch = this.epoch;
    if (this.dismissingEpoch === epoch) return;
    // Input can reach the next visible window before the previous hide is delivered.
    this.dismissingEpoch = epoch;
    let accepted = false;
    try {
      accepted = await invoke<boolean>('dismiss_launcher', { epoch, blur });
    } finally {
      if (!accepted && this.dismissingEpoch === epoch) {
        this.dismissingEpoch = undefined;
        this.port.dismissalRefused();
      }
    }
  }

  dragStart = (e: PointerEvent) => {
    if (
      e.button === 0 &&
      e.target instanceof Element &&
      !e.target.closest(NO_DRAG)
    )
      this.clicked = { x: e.screenX, y: e.screenY };
  };

  dragMove = (e: PointerEvent) => {
    if (!this.clicked || !(e.buttons & 1)) {
      this.clicked = null;
      return;
    }
    if (Math.hypot(e.screenX - this.clicked.x, e.screenY - this.clicked.y) >= 4) {
      this.clicked = null;
      void invoke('move_launcher').catch((e) => (this.error = String(e)));
    }
  };

  doubleClick = (e: MouseEvent) => {
    if (e.target instanceof Element && !e.target.closest(NO_DRAG))
      this.port.resetPosition();
  };

  summoned = (id: number) => {
    if (id <= this.epoch) return;
    this.port.beforeSummon(id);
    this.epoch = id;
    const restore = !this.earlyInput;
    this.phase = 'visible';
    this.dismissingEpoch = undefined;
    this.onFocus();
    this.port.afterSummon(id, restore);
    const received = performance.now();
    requestAnimationFrame(() => {
      const frameMs = performance.now() - received;
      const ch = new MessageChannel();
      ch.port1.onmessage = async () => {
        ch.port1.close();
        ch.port2.close();
        const sample = await invoke<Timing | null>('report_painted', {
          epoch: id,
          frameMs,
          focused: document.hasFocus() && this.port.paintedFocus(),
        });
        if (sample && this.epoch === id) this.timing = sample;
      };
      ch.port2.postMessage(null);
    });
  };

  beginInput() {
    if (this.phase !== 'hidden') return false;
    this.phase = 'early-input';
    return true;
  }

  updateFeeds = () => {
    const { tasks, search } = this.port.feedScope();
    untrack(() => {
      this.taskFeed.setScope(tasks);
      this.searchFeed.setScope(search);
    });
  };

  private onHidden = (payload: Hidden) => {
    if (payload.epoch !== this.epoch || !this.visible) return;
    this.phase = 'hidden';
    this.dismissingEpoch = undefined;
    this.dim = false;
    this.blurGeneration++;
    this.dragOver = false;
    this.clicked = null;
    this.taskFeed.setScope(null);
    this.port.hidden(payload);
  };

  mount = () => {
    const unlisten: UnlistenFn[] = [];
    let closed = false;
    // Listeners registered after unmount are released at once.
    const keep = (f: UnlistenFn) => {
      if (closed) f();
      else unlisten.push(f);
    };
    const observer = new ResizeObserver(([entry]) => {
      const height = Math.ceil(entry.borderBoxSize[0]?.blockSize ?? this.elements.surface.offsetHeight);
      void invoke('resize_launcher', { height });
    });
    const start = async () => {
      keep(await intake.listenForFiles());
      void this.port.startActivity().catch((error) => { if (!closed) this.error = String(error); });
      keep(
        await listen<boolean>('order-activation', (e) => {
          if (this.visible) {
            if (e.payload) this.onFocus();
            else this.onBlur(true);
          }
        }),
      );
      keep(await listen<number>('order-summoned', (e) => this.summoned(e.payload)));
      const queueTest = ({ payload }: { payload: TestDraft }) => {
        if (payload.epoch >= this.epoch) {
          this.port.queueTest(payload);
        }
      };
      keep(await listen<WireSettingsTestDraft>('order-settings-test', ({ payload }) => queueTest({ payload: decodeTest(payload) })));
      keep(await listen<WireCommandTestDraft>('order-settings-test-command', ({ payload }) => queueTest({ payload: decodeCommandTest(payload) })));
      keep(await listen<ChatBarOpened>('chat-bar-opened', ({ payload }) => this.port.conversationOpened(payload)));
      keep(await listen<number>('order-bar-focus', ({ payload }) => {
        if (this.visible && payload === this.epoch) this.port.focusConversation();
      }));
      keep(await listen<ChatBarChanged>('chat-bar-changed', ({ payload }) => {
        if (this.visible && payload.epoch === this.epoch) this.port.refreshConversation(this.epoch);
      }));
      keep(await listen<Hidden>('order-hidden', ({ payload }) => this.onHidden(payload)));
      keep(await listen<WireCatalog>('order-catalog', ({ payload }) => this.port.applyCatalog(decodeCatalog(payload))));
      keep(await listen<TaskGeneration | null>('order-tasks-changed', (event) => this.taskFeed.changed(event.payload)));
      keep(await listen<SearchBatch>('order-search-batch', ({ payload }) => this.searchFeed.accept(payload)));
      const initial = await invoke<WireCatalog>('get_catalog');
      if (closed) return;
      this.port.applyCatalog(decodeCatalog(initial));
      await tick();
      if (closed) return;
      observer.observe(this.elements.surface);
      this.port.focusEditor();
      await invoke('launcher_ready');
    };
    void start().catch((e) => (this.error = String(e)));
    return () => {
      closed = true;
      unlisten.forEach((f) => f());
      observer.disconnect();
      this.taskFeed.setScope(null);
      this.searchFeed.setScope(null);
      this.port.dispose();
    };
  };
}
