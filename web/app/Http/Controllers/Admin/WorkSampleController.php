<?php

namespace App\Http\Controllers\Admin;

use App\Assistant\SampleRefused;
use App\Assistant\Script;
use App\Assistant\WorkSamples;
use App\Http\Controllers\Controller;
use App\Models\WorkSample;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;
use Symfony\Component\HttpFoundation\BinaryFileResponse;

/**
 * "Our work" in the admin (docs/whatsapp-assistant.md): the photos and videos
 * the WhatsApp assistant sends after a customer picks a kind of design, or
 * asks to see examples. Files go up one per request (the server takes at most
 * 24 MB per request), and only what WhatsApp accepts is kept.
 */
class WorkSampleController extends Controller
{
    public function index(Script $script): InertiaResponse
    {
        $samples = WorkSample::query()->orderBy('position')->orderBy('id')->get();

        return Inertia::render('Admin/Work', [
            'groups' => array_map(fn (string $g) => [
                'key' => $g,
                'title' => $script->optionTitle('en', 'brand_need', $g),
                'note' => (string) ($script->copy('en', 'steps')['brand_need']['options'][$g][1] ?? ''),
            ], WorkSamples::groups()),
            'samples' => $samples->map(fn (WorkSample $s) => self::row($s))->values()->all(),
            'settings' => [
                'per_pick' => (int) config('whatsapp_assistant.samples_per_pick'),
                'videos' => (bool) config('whatsapp_assistant.samples_videos'),
                'on' => (bool) config('whatsapp_assistant.on'),
                'max_image' => WorkSamples::MAX_IMAGE,
                'max_video' => WorkSamples::MAX_VIDEO,
                'limits' => WorkSamples::LIMITS,
            ],
            'routes' => ['store' => route('admin.work.store'), 'assistant' => route('admin.whatsapp.index')],
        ]);
    }

    /** One file (JSON, for the uploader's progress). */
    public function store(Request $request, WorkSamples $samples): JsonResponse
    {
        $v = $request->validate([
            'file' => ['required', 'file'],
            'group' => ['required', Rule::in(WorkSamples::groups())],
            'caption_en' => ['nullable', 'string', 'max:900'],
            'caption_sw' => ['nullable', 'string', 'max:900'],
        ], [
            'file.required' => 'Choose a file.',
            'file.uploaded' => 'The file did not arrive. '.WorkSamples::LIMITS,
            'group.*' => 'Choose what kind of work this is.',
        ]);
        $file = $request->file('file');
        try {
            $sample = $samples->store((string) $file->getRealPath(), (string) $file->getClientOriginalName(), $v['group'], $v['caption_en'] ?? null, $v['caption_sw'] ?? null);
        } catch (SampleRefused $e) {
            return response()->json(['message' => $e->getMessage(), 'errors' => ['file' => [$e->getMessage()]]], 422);
        }

        return response()->json(['sample' => self::row($sample)], 201);
    }

    public function update(Request $request, WorkSample $sample): RedirectResponse
    {
        $action = $request->validate(['action' => ['required', 'in:edit,show,hide,up,down,retry']])['action'];
        switch ($action) {
            case 'edit':
                $v = $request->validate([
                    'group' => ['required', Rule::in(WorkSamples::groups())],
                    'caption_en' => ['nullable', 'string', 'max:900'],
                    'caption_sw' => ['nullable', 'string', 'max:900'],
                ]);
                if ($v['group'] !== $sample->group) {
                    $sample->position = (int) WorkSample::query()->where('group', $v['group'])->max('position') + 1;
                }
                $sample->fill([
                    'group' => $v['group'],
                    'caption_en' => filled($v['caption_en'] ?? null) ? trim($v['caption_en']) : null,
                    'caption_sw' => filled($v['caption_sw'] ?? null) ? trim($v['caption_sw']) : null,
                ])->save();

                return back()->with('notice', 'Saved.');
            case 'show':
            case 'hide':
                $sample->update(['visible' => $action === 'show']);

                return back()->with('notice', $action === 'show' ? 'The assistant can send it again.' : 'Hidden: the assistant will not send it, and its link stops working.');
            case 'retry':
                $sample->update(['last_error' => null, 'last_failed_at' => null]);

                return back()->with('notice', 'The assistant will try sending it again.');
            default:
                self::move($sample, $action === 'up' ? -1 : 1);

                return back();
        }
    }

    public function destroy(WorkSample $sample, WorkSamples $samples): RedirectResponse
    {
        $samples->delete($sample);

        return back()->with('notice', "Deleted $sample->name.");
    }

    /** The file for the admin's preview, also while hidden. */
    public function file(Request $request, WorkSample $sample): BinaryFileResponse
    {
        // ?size=sm: the light web copy for the page's tiles (a photo only, when it can be made)
        $web = $request->query('size') === 'sm' ? WorkSamples::web($sample, 'sm') : null;
        $path = $web ?? WorkSamples::path($sample);
        abort_unless(is_file($path), 404);

        return response()->file($path, ['Content-Type' => $web ? 'image/webp' : $sample->mime, 'Cache-Control' => 'private, max-age=3600', 'X-Content-Type-Options' => 'nosniff']);
    }

    /** Swaps a sample with its neighbour in the group (positions are renumbered 1, 2, 3…). */
    private static function move(WorkSample $sample, int $by): void
    {
        $list = WorkSample::query()->where('group', $sample->group)->orderBy('position')->orderBy('id')->get()->values();
        $at = $list->search(fn (WorkSample $s) => $s->id === $sample->id);
        $to = $at + $by;
        if ($at === false || $to < 0 || $to >= $list->count()) {
            return;
        }
        $items = $list->all();
        [$items[$at], $items[$to]] = [$items[$to], $items[$at]];
        foreach ($items as $n => $s) {
            if ($s->position !== $n + 1) {
                $s->forceFill(['position' => $n + 1])->save();
            }
        }
    }

    /** @return array<string, mixed> */
    private static function row(WorkSample $s): array
    {
        return [
            'id' => $s->id,
            'group' => $s->group,
            'kind' => $s->kind,
            'name' => $s->name,
            'mime' => $s->mime,
            'bytes' => $s->bytes,
            'size' => WorkSamples::size($s->bytes),
            'caption_en' => $s->caption_en,
            'caption_sw' => $s->caption_sw,
            'position' => $s->position,
            'visible' => $s->visible,
            'last_error' => $s->last_error,
            'last_failed_at' => $s->last_failed_at?->toIso8601String(),
            'created_at' => $s->created_at?->toIso8601String(),
            'link' => $s->link(),
            'preview' => route('admin.work.file', $s),
            'thumb' => $s->kind === 'image' && WorkSamples::webReady() ? route('admin.work.file', [$s, 'size' => 'sm']) : null,
            'update' => route('admin.work.update', $s),
            'destroy' => route('admin.work.destroy', $s),
        ];
    }
}
