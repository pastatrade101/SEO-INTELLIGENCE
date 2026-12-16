<?php

namespace App\Http\Controllers\Api;

use App\Http\Api\Envelope;
use App\Http\Controllers\Controller;
use App\Models\Review;
use App\Services\ReviewMailer;
use App\Services\WhatsAppAlerts;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

use function Illuminate\Support\defer;

/**
 * Public, no sign-in: the reviews pastatrade101.com shows, and the review
 * page a client opens from their own link. On pastatrade101.com the shared
 * Caddy serves these under /review-api/ (docs/reviews.md).
 */
class ReviewApiController extends Controller
{
    /** The published reviews, newest first, with the average. */
    public function index(): JsonResponse
    {
        $published = Review::query()->where('status', 'published');
        $count = (clone $published)->count();
        $average = $count > 0 ? round((float) (clone $published)->avg('rating'), 1) : null;
        $items = $published->orderByDesc('published_at')->orderByDesc('id')
            ->limit((int) config('seo.reviews.public_limit', 24))->get()
            ->map(fn (Review $r) => $r->publicRow())->values()->all();

        return Envelope::ok(['items' => $items, 'count' => $count, 'average' => $average])
            ->header('Cache-Control', 'public, max-age=300');
    }

    /** What the client's page needs: who the link is for and, once sent, their review. */
    public function invite(string $code): JsonResponse
    {
        $review = $this->find($code);
        if ($review->status === 'new') {
            $review->update(['status' => 'opened', 'opened_at' => now()]);
        }

        return Envelope::ok(self::page($review))->header('Cache-Control', 'no-store');
    }

    /** The client sends (or, until it is published, changes) their review. */
    public function submit(Request $request, string $code, ReviewMailer $mailer, WhatsAppAlerts $whatsapp): JsonResponse
    {
        $review = $this->find($code);
        if (! $review->open()) {
            return Envelope::error(409, 'closed', 'Thank you! Your review has already been received.');
        }
        $v = $request->validate([
            'name' => ['required', 'string', 'min:2', 'max:80'],
            'company' => ['nullable', 'string', 'max:120'],
            'rating' => ['required', 'integer', 'between:1,5'],
            // Two or three sentences: the portfolio's cards are one height, so the reviews are of a size.
            'text' => ['required', 'string', 'min:'.Review::TEXT_MIN, 'max:'.Review::TEXT_MAX],
            'language' => ['required', Rule::in(array_keys(Review::LANGUAGES))],
            'consent' => ['accepted'],
            // A field people never see: a bot that fills it is answered as if it worked.
            'website' => ['nullable', 'string', 'max:200'],
        ]);
        if (filled($v['website'] ?? null)) {
            return Envelope::ok(['state' => 'submitted'], 'Received');
        }
        $first = $review->status !== 'submitted';
        $review->update([
            'name' => trim($v['name']),
            'company' => filled($v['company'] ?? null) ? trim($v['company']) : null,
            'rating' => (int) $v['rating'],
            'body' => trim(preg_replace("/\r\n?/", "\n", $v['text'])),
            'language' => $v['language'],
            'consent' => true,
            'status' => 'submitted',
            'submitted_at' => now(),
        ]);
        defer(fn () => $mailer->submitted($review, $first));
        if ($first) {
            defer(fn () => $whatsapp->review($review));
        }

        return Envelope::ok(self::page($review), 'Received');
    }

    private function find(string $code): Review
    {
        $clean = Review::cleanCode($code);

        return Review::query()->where('code', $clean ?? '')->firstOrFail();
    }

    /** @return array<string, mixed> */
    private static function page(Review $review): array
    {
        return [
            'for' => $review->client_name,
            'company' => $review->client_company,
            'project' => $review->project,
            // open: write it; submitted: sent, can still change it; closed: published or hidden.
            'state' => $review->open() ? ($review->status === 'submitted' ? 'submitted' : 'open') : 'closed',
            'review' => $review->hasReview() ? [
                'name' => $review->name,
                'company' => $review->company,
                'rating' => $review->rating,
                'text' => $review->body,
                'language' => $review->language,
            ] : null,
        ];
    }
}
