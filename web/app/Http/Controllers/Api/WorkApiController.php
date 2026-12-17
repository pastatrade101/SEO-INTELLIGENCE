<?php

namespace App\Http\Controllers\Api;

use App\Assistant\Script;
use App\Assistant\WorkSamples;
use App\Http\Api\Envelope;
use App\Http\Controllers\Controller;
use App\Models\WorkSample;
use Illuminate\Http\JsonResponse;

/**
 * Public, no sign-in: the work pastatrade101.com shows in its Graphics &
 * motion section (docs/whatsapp-assistant.md), like the reviews it shows.
 * Every shown sample, photos and videos, by kind in the list's order, then
 * in the owner's order. The files come from /media/work/…: a hidden or
 * deleted sample leaves this list within the cache time, and its file
 * answers 404 at once.
 */
class WorkApiController extends Controller
{
    /** More than a page can show; the site never needs them all. */
    private const LIMIT = 120;

    public function index(Script $script): JsonResponse
    {
        $order = array_flip(WorkSamples::groups());
        $samples = WorkSample::query()->where('visible', true)->whereIn('group', array_keys($order))
            ->orderBy('position')->orderBy('id')->limit(self::LIMIT)->get()
            ->sortBy(fn (WorkSample $s) => $order[$s->group])->values();
        $groups = $samples->countBy('group')->map(fn (int $count, string $key) => [
            'key' => $key, 'title' => $script->optionTitle('en', 'brand_need', $key), 'count' => $count,
        ])->values()->all();
        // a photo's light web copies (WebP), when the server can make them: the small one for a tile, the large one
        // for the full view; the original stays for WhatsApp
        $web = WorkSamples::webReady();
        $items = $samples->map(fn (WorkSample $s) => [
            'id' => $s->id,
            'group' => $s->group,
            'kind' => $s->kind,
            'url' => $s->link(),
            'thumb' => $web && $s->kind === 'image' ? $s->webLink('sm') : null,
            'large' => $web && $s->kind === 'image' ? $s->webLink('lg') : null,
            'caption' => ['en' => $s->caption_en, 'sw' => $s->caption_sw],
        ])->all();

        return Envelope::ok(['groups' => $groups, 'items' => $items, 'count' => count($items)])
            ->header('Cache-Control', 'public, max-age=300');
    }
}
