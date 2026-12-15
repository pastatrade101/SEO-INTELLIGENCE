<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\Review;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/**
 * Client reviews for pastatrade101.com: make a link for a client, see what
 * they sent, publish it to the portfolio's home page or hide it.
 */
class ReviewController extends Controller
{
    public function index(): InertiaResponse
    {
        $reviews = Review::query()
            // Waiting for the admin first, then the newest links.
            ->orderByRaw("case when status = 'submitted' then 0 else 1 end")
            ->latest()->orderByDesc('id')->limit(300)->get();
        $published = Review::query()->where('status', 'published');

        return Inertia::render('Admin/Reviews', [
            'reviews' => $reviews->map(fn (Review $r) => self::row($r))->values()->all(),
            'counts' => Review::query()->selectRaw('status, count(*) as n')->groupBy('status')->pluck('n', 'status'),
            'average' => ($n = (clone $published)->count()) > 0 ? round((float) $published->avg('rating'), 1) : null,
            'store' => route('admin.reviews.store'),
            'site' => rtrim(preg_replace('~/review/?$~', '', (string) config('seo.reviews.link_base')), '/'),
            'created' => session('review_created'),
        ]);
    }

    public function store(Request $request): RedirectResponse
    {
        $v = $request->validate(self::linkRules());
        $review = Review::create([...$v, 'code' => Review::newCode(), 'status' => 'new']);

        return back()->with('review_created', $review->id)->with('notice', "Review link made for $review->client_name.");
    }

    public function update(Request $request, Review $review): RedirectResponse
    {
        $action = $request->validate(['action' => ['required', 'in:publish,hide,edit']])['action'];
        if ($action === 'edit') {
            $v = $request->validate([
                ...self::linkRules(),
                // The review's shown name and company, e.g. a typo the client asked to fix.
                'name' => ['nullable', 'string', 'min:2', 'max:80'],
                'company' => ['nullable', 'string', 'max:120'],
                'language' => ['nullable', Rule::in(array_keys(Review::LANGUAGES))],
            ]);
            if (! $review->hasReview()) {
                unset($v['name'], $v['company'], $v['language']);
            } else {
                $v = array_filter($v, fn ($value, $key) => $value !== null || ! in_array($key, ['name', 'language'], true), ARRAY_FILTER_USE_BOTH);
            }
            $review->update($v);

            return back()->with('notice', 'Saved.');
        }
        if (! $review->hasReview()) {
            return back()->withErrors(['review' => "$review->client_name has not sent a review yet."]);
        }
        if ($action === 'publish') {
            $review->update(['status' => 'published', 'published_at' => $review->published_at ?? now()]);

            return back()->with('notice', 'Published: it shows on pastatrade101.com within a few minutes.');
        }
        $review->update(['status' => 'hidden']);

        return back()->with('notice', 'Hidden from pastatrade101.com.');
    }

    public function destroy(Review $review): RedirectResponse
    {
        $name = $review->client_name;
        $review->delete();

        return back()->with('notice', "Deleted the review link for $name. The link no longer opens.");
    }

    /** @return array<string, list<string>> */
    private static function linkRules(): array
    {
        return [
            'client_name' => ['required', 'string', 'min:2', 'max:120'],
            'client_company' => ['nullable', 'string', 'max:120'],
            'project' => ['nullable', 'string', 'max:255'],
            'email' => ['nullable', 'email', 'max:255'],
            'note' => ['nullable', 'string', 'max:500'],
        ];
    }

    /** @return array<string, mixed> */
    private static function row(Review $r): array
    {
        return [
            'id' => $r->id,
            'code' => $r->code,
            'link' => $r->link(),
            'client_name' => $r->client_name,
            'client_company' => $r->client_company,
            'project' => $r->project,
            'email' => $r->email,
            'note' => $r->note,
            'status' => $r->status,
            'name' => $r->name,
            'company' => $r->company,
            'initials' => Review::initials($r->name ?: $r->client_name),
            'rating' => $r->rating,
            'text' => $r->body,
            'language' => $r->language,
            'created_at' => $r->created_at?->toIso8601String(),
            'opened_at' => $r->opened_at?->toIso8601String(),
            'submitted_at' => $r->submitted_at?->toIso8601String(),
            'published_at' => $r->published_at?->toIso8601String(),
            'update' => route('admin.reviews.update', $r),
            'destroy' => route('admin.reviews.destroy', $r),
        ];
    }
}
