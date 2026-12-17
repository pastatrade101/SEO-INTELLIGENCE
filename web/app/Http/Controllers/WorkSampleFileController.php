<?php

namespace App\Http\Controllers;

use App\Assistant\WorkSamples;
use App\Models\WorkSample;
use Symfony\Component\HttpFoundation\BinaryFileResponse;

/**
 * A work sample's file, for WhatsApp to fetch when the assistant sends it
 * (docs/whatsapp-assistant.md). No sign-in and no expiry, because a queued
 * reply may be retried minutes later. A hidden or deleted sample is gone (404).
 * The exact content type and length, as WhatsApp checks both.
 */
class WorkSampleFileController extends Controller
{
    public function __invoke(string $file): BinaryFileResponse
    {
        if (preg_match('~^(\d{1,18})-([0-9a-f]{16})\.(jpg|png|mp4)$~', $file, $m) !== 1) {
            abort(404);
        }
        $sample = WorkSample::find((int) $m[1]);
        if ($sample === null || ! $sample->visible || $sample->hashPart() !== $m[2] || $sample->extension() !== $m[3]) {
            abort(404);
        }
        $path = WorkSamples::path($sample);
        if (! is_file($path)) {
            abort(404);
        }

        return response()->file($path, [
            'Content-Type' => $sample->mime,
            // The address changes with the file, so a day of caching is safe.
            'Cache-Control' => 'public, max-age=86400',
            'X-Content-Type-Options' => 'nosniff',
            'X-Robots-Tag' => 'noindex',
        ]);
    }
}
