<script setup lang="ts">
import Image from '@tiptap/extension-image';
import Link from '@tiptap/extension-link';
import StarterKit from '@tiptap/starter-kit';
import { EditorContent, useEditor } from '@tiptap/vue-3';
import {
  Bold,
  Code,
  Code2,
  Eye,
  Heading2,
  Heading3,
  ImagePlus,
  Italic,
  Link2,
  List,
  ListOrdered,
  Quote,
  Redo2,
  Undo2,
} from 'lucide-vue-next';
import { onBeforeUnmount, ref, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    modelValue: string;
    disabled?: boolean;
  }>(),
  {
    disabled: false,
  },
);

const emit = defineEmits<{
  'update:modelValue': [value: string];
}>();

const mode = ref<'visual' | 'html'>('visual');
const promptKind = ref<'link' | 'image' | null>(null);
const urlInput = ref('');
const urlAltInput = ref('');

const editor = useEditor({
  content: props.modelValue || '<p></p>',
  editable: !props.disabled,
  extensions: [
    StarterKit.configure({
      link: false,
    }),
    Link.configure({
      openOnClick: false,
      HTMLAttributes: {
        rel: 'noopener noreferrer nofollow',
        target: '_blank',
      },
    }),
    Image.configure({
      HTMLAttributes: {
        class: 'rounded-lg max-w-full h-auto my-4',
      },
    }),
  ],
  editorProps: {
    attributes: {
      class:
        'blog-tiptap-editor min-h-[280px] max-h-[460px] overflow-y-auto px-4 py-3 text-sm leading-relaxed text-text-primary focus:outline-none',
    },
  },
  onUpdate: ({ editor: instance }) => {
    emit('update:modelValue', instance.getHTML());
  },
});

watch(
  () => props.modelValue,
  (nextValue) => {
    const instance = editor.value;
    if (!instance) return;
    const normalized = nextValue || '<p></p>';
    if (instance.getHTML() !== normalized) {
      instance.commands.setContent(normalized, { emitUpdate: false });
    }
  },
);

watch(
  () => props.disabled,
  (isDisabled) => {
    editor.value?.setEditable(!isDisabled);
  },
);

onBeforeUnmount(() => {
  editor.value?.destroy();
});

function switchMode(nextMode: 'visual' | 'html'): void {
  if (mode.value === nextMode) return;
  if (nextMode === 'visual' && editor.value) {
    editor.value.commands.setContent(props.modelValue || '<p></p>', { emitUpdate: false });
  }
  mode.value = nextMode;
  promptKind.value = null;
}

function openUrlPrompt(kind: 'link' | 'image'): void {
  if (props.disabled) return;
  if (promptKind.value === kind) {
    promptKind.value = null;
    return;
  }
  if (kind === 'link' && editor.value) {
    const existingHref = editor.value.getAttributes('link').href;
    urlInput.value = typeof existingHref === 'string' ? existingHref : '';
  } else {
    urlInput.value = '';
    urlAltInput.value = '';
  }
  promptKind.value = kind;
}

function applyUrlPrompt(): void {
  const instance = editor.value;
  if (!instance || !promptKind.value) return;
  const trimmed = urlInput.value.trim();

  if (promptKind.value === 'link') {
    if (!trimmed) {
      instance.chain().focus().extendMarkRange('link').unsetLink().run();
    } else if (/^https?:\/\//i.test(trimmed) || trimmed.startsWith('/')) {
      instance.chain().focus().extendMarkRange('link').setLink({ href: trimmed }).run();
    }
  } else if (promptKind.value === 'image' && trimmed) {
    if (/^https?:\/\//i.test(trimmed) || trimmed.startsWith('/')) {
      instance
        .chain()
        .focus()
        .setImage({
          src: trimmed,
          alt: urlAltInput.value.trim() || undefined,
        })
        .run();
    }
  }

  promptKind.value = null;
  urlInput.value = '';
  urlAltInput.value = '';
}
</script>

<template>
  <div class="overflow-hidden rounded-lg border border-border bg-canvas">
    <!-- Toolbar -->
    <div
      class="flex flex-wrap items-center justify-between gap-2 border-b border-border bg-surface-subtle px-2.5 py-2"
    >
      <div v-if="mode === 'visual' && editor" class="flex flex-wrap items-center gap-1">
        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('heading', { level: 2 })"
          title="Heading 2"
          aria-label="Heading 2"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('heading', { level: 2 })
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleHeading({ level: 2 }).run()"
        >
          <Heading2 class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('heading', { level: 3 })"
          title="Heading 3"
          aria-label="Heading 3"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('heading', { level: 3 })
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleHeading({ level: 3 }).run()"
        >
          <Heading3 class="h-4 w-4" aria-hidden="true" />
        </button>

        <span class="mx-0.5 h-4 w-px bg-border" aria-hidden="true" />

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('bold')"
          title="Bold"
          aria-label="Bold"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('bold')
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleBold().run()"
        >
          <Bold class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('italic')"
          title="Italic"
          aria-label="Italic"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('italic')
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleItalic().run()"
        >
          <Italic class="h-4 w-4" aria-hidden="true" />
        </button>

        <span class="mx-0.5 h-4 w-px bg-border" aria-hidden="true" />

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('bulletList')"
          title="Bullet List"
          aria-label="Bullet List"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('bulletList')
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleBulletList().run()"
        >
          <List class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('orderedList')"
          title="Ordered List"
          aria-label="Ordered List"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('orderedList')
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleOrderedList().run()"
        >
          <ListOrdered class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('blockquote')"
          title="Blockquote"
          aria-label="Blockquote"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('blockquote')
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleBlockquote().run()"
        >
          <Quote class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('codeBlock')"
          title="Code Block"
          aria-label="Code Block"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('codeBlock')
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="editor.chain().focus().toggleCodeBlock().run()"
        >
          <Code class="h-4 w-4" aria-hidden="true" />
        </button>

        <span class="mx-0.5 h-4 w-px bg-border" aria-hidden="true" />

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="editor.isActive('link') || promptKind === 'link'"
          title="Sisipkan Link"
          aria-label="Sisipkan Link"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            editor.isActive('link') || promptKind === 'link'
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="openUrlPrompt('link')"
        >
          <Link2 class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled"
          :aria-pressed="promptKind === 'image'"
          title="Sisipkan Gambar via URL"
          aria-label="Sisipkan Gambar via URL"
          :class="[
            'inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-xs font-semibold transition-colors disabled:opacity-40',
            promptKind === 'image'
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:bg-surface hover:text-text-primary',
          ]"
          @click="openUrlPrompt('image')"
        >
          <ImagePlus class="h-4 w-4" aria-hidden="true" />
        </button>

        <span class="mx-0.5 h-4 w-px bg-border" aria-hidden="true" />

        <button
          type="button"
          :disabled="disabled || !editor.can().undo()"
          title="Undo"
          aria-label="Undo"
          class="inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-text-secondary hover:bg-surface hover:text-text-primary disabled:opacity-35"
          @click="editor.chain().focus().undo().run()"
        >
          <Undo2 class="h-4 w-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          :disabled="disabled || !editor.can().redo()"
          title="Redo"
          aria-label="Redo"
          class="inline-flex h-8 min-w-[32px] cursor-pointer items-center justify-center rounded px-1.5 text-text-secondary hover:bg-surface hover:text-text-primary disabled:opacity-35"
          @click="editor.chain().focus().redo().run()"
        >
          <Redo2 class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      <span v-else class="text-[11px] font-medium text-text-secondary">
        Mode Sumber HTML Langsung
      </span>

      <div class="inline-flex rounded-md border border-border bg-surface p-0.5">
        <button
          type="button"
          class="inline-flex h-7 cursor-pointer items-center gap-1 rounded px-2.5 text-[11px] font-semibold transition-colors"
          :class="mode === 'visual' ? 'bg-accent text-on-accent' : 'text-text-secondary hover:text-text-primary'"
          @click="switchMode('visual')"
        >
          <Eye class="h-3.5 w-3.5" aria-hidden="true" />
          <span>Visual</span>
        </button>
        <button
          type="button"
          class="inline-flex h-7 cursor-pointer items-center gap-1 rounded px-2.5 text-[11px] font-semibold transition-colors"
          :class="mode === 'html' ? 'bg-accent text-on-accent' : 'text-text-secondary hover:text-text-primary'"
          @click="switchMode('html')"
        >
          <Code2 class="h-3.5 w-3.5" aria-hidden="true" />
          <span>HTML</span>
        </button>
      </div>
    </div>

    <!-- Inline Link / Image URL Bar -->
    <div
      v-if="promptKind && mode === 'visual'"
      class="flex flex-wrap items-center gap-2 border-b border-border bg-surface px-3 py-2"
    >
      <input
        v-model="urlInput"
        type="text"
        :placeholder="
          promptKind === 'link'
            ? 'https://ekalliptus.com/id/...'
            : 'https://... atau /blog/nama-gambar.svg'
        "
        class="h-8 min-w-[200px] flex-1 rounded border border-border bg-canvas px-2.5 text-xs text-text-primary focus:border-accent focus:outline-none"
        @keydown.enter.prevent="applyUrlPrompt"
      />
      <input
        v-if="promptKind === 'image'"
        v-model="urlAltInput"
        type="text"
        placeholder="Alt text gambar (opsional)"
        class="h-8 min-w-[150px] flex-1 rounded border border-border bg-canvas px-2.5 text-xs text-text-primary focus:border-accent focus:outline-none"
        @keydown.enter.prevent="applyUrlPrompt"
      />
      <button
        type="button"
        class="h-8 cursor-pointer rounded bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover"
        @click="applyUrlPrompt"
      >
        Terapkan
      </button>
      <button
        type="button"
        class="h-8 cursor-pointer rounded border border-border px-2.5 text-xs font-medium text-text-secondary hover:text-text-primary"
        @click="promptKind = null"
      >
        Batal
      </button>
    </div>

    <!-- Editor Surface -->
    <EditorContent v-if="mode === 'visual'" :editor="editor" />
    <textarea
      v-else
      :value="modelValue"
      :disabled="disabled"
      rows="14"
      spellcheck="false"
      placeholder="<h2>Judul Bagian</h2><p>Konten artikel HTML...</p>"
      class="w-full resize-y bg-canvas px-4 py-3 font-mono text-xs leading-relaxed text-text-primary focus:outline-none disabled:opacity-50"
      @input="emit('update:modelValue', ($event.target as HTMLTextAreaElement).value)"
    />
  </div>
</template>

<style scoped>
:deep(.blog-tiptap-editor h2) {
  margin-top: 1.15rem;
  margin-bottom: 0.45rem;
  font-size: 1.15rem;
  font-weight: 700;
}

:deep(.blog-tiptap-editor h3) {
  margin-top: 0.95rem;
  margin-bottom: 0.35rem;
  font-size: 1rem;
  font-weight: 600;
}

:deep(.blog-tiptap-editor p) {
  margin-bottom: 0.65rem;
}

:deep(.blog-tiptap-editor ul) {
  margin-bottom: 0.65rem;
  list-style-type: disc;
  padding-left: 1.4rem;
}

:deep(.blog-tiptap-editor ol) {
  margin-bottom: 0.65rem;
  list-style-type: decimal;
  padding-left: 1.4rem;
}

:deep(.blog-tiptap-editor blockquote) {
  margin: 0.75rem 0;
  border-left: 3px solid var(--color-accent, #2563eb);
  padding-left: 0.85rem;
  opacity: 0.9;
}

:deep(.blog-tiptap-editor pre) {
  margin: 0.75rem 0;
  overflow-x: auto;
  border-radius: 0.5rem;
  background: rgba(15, 23, 42, 0.85);
  padding: 0.75rem;
  font-size: 0.8rem;
  color: #f8fafc;
}

:deep(.blog-tiptap-editor a) {
  color: var(--color-accent, #2563eb);
  text-decoration: underline;
}
</style>
