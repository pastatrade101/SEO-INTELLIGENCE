<?php

namespace App\Services;

use App\Models\Review;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;

/**
 * "New review from …" to the business inbox (seo.contact.email) through
 * Resend, the quote form's account. The inbox's own alerts bring it to the
 * owner's phone. Best effort: the review is already stored.
 */
class ReviewMailer
{
    public function __construct(private readonly QuoteMailer $quotes) {}

    public function submitted(Review $review, bool $first): void
    {
        if (! $this->quotes->configured()) {
            return;
        }
        $stars = str_repeat('★', (int) $review->rating).str_repeat('☆', 5 - (int) $review->rating);
        $who = $review->name ?: $review->client_name;
        $subject = ($first ? 'New review' : 'Review changed').": $who $stars";
        // From APP_URL, not the request: reviews arrive through pastatrade101.com.
        $admin = rtrim((string) config('app.url'), '/').'/admin/reviews';
        $lines = [
            ($first ? "$who sent a review through their link." : "$who changed their review.").' It is not on pastatrade101.com until you publish it.',
            '',
            "Rating: $stars ({$review->rating} of 5)",
            'Name shown: '.$who.($review->company ? ' · '.$review->company : ''),
            'Language: '.(Review::LANGUAGES[$review->language] ?? 'English'),
            '',
            (string) $review->body,
            '',
            "Publish or hide it: $admin",
        ];
        $text = implode("\n", $lines);
        $html = '<div style="font-family:-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica,Arial,sans-serif;font-size:15px;line-height:1.55;color:#1c2430;max-width:560px">'
            .'<p>'.e($lines[0]).'</p>'
            .'<p style="font-size:20px;color:#c97a00;margin:0">'.e($stars).'</p>'
            .'<p style="margin:4px 0 14px;color:#56636f">'.e('Name shown: '.$who.($review->company ? ' · '.$review->company : '')).' · '.e(Review::LANGUAGES[$review->language] ?? 'English').'</p>'
            .'<blockquote style="margin:0;padding:14px 16px;background:#f6f3ee;border-radius:10px;white-space:pre-line">'.e((string) $review->body).'</blockquote>'
            .'<p style="margin-top:18px"><a href="'.e($admin).'" style="display:inline-block;padding:10px 16px;border-radius:8px;background:#1c2430;color:#ffffff;text-decoration:none;font-weight:600">Publish or hide it</a></p>'
            .'</div>';
        try {
            $res = Http::withToken((string) config('services.resend.key'))->acceptJson()->timeout(15)
                ->post('https://api.resend.com/emails', [
                    'from' => config('seo.quote.from'),
                    'to' => [config('seo.contact.email')],
                    'subject' => $subject,
                    'text' => $text,
                    'html' => $html,
                ]);
            if (! $res->successful()) {
                throw new \RuntimeException('Resend answered '.$res->status());
            }
        } catch (\Throwable $e) {
            Log::warning('reviews: the new-review e-mail failed', ['review' => $review->id, 'error' => mb_substr($e->getMessage(), 0, 200)]);
        }
    }
}
