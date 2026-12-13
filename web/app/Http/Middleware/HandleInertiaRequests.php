<?php

namespace App\Http\Middleware;

use App\Services\QuoteMailer;
use Illuminate\Http\Request;
use Inertia\Middleware;

class HandleInertiaRequests extends Middleware
{
    /** The root template loaded on the first page visit. */
    protected $rootView = 'app';

    /**
     * Props every page receives. Validation errors are shared by Inertia
     * itself; the home link lets every page go back to the start form, and
     * the contact powers the "Request a quote" buttons.
     *
     * @return array<string, mixed>
     */
    public function share(Request $request): array
    {
        return [
            ...parent::share($request),
            'app' => [
                'name' => config('app.name'),
                'home' => route('home'),
                'start' => route('scans.start'),
                'debug' => (bool) config('app.debug'),
                // Checks are deleted this many hours after they finish (0: kept).
                'keep_hours' => (int) config('seo.keep_hours'),
            ],
            'contact' => self::contact(),
            'quote' => [
                'email_ready' => app(QuoteMailer::class)->configured(),
                'reply_time' => (string) config('seo.quote.reply_time'),
            ],
            'flash' => [
                'quote_sent' => fn () => $request->session()->get('quote_sent'),
                'expired' => fn () => $request->session()->get('expired'),
            ],
        ];
    }

    /**
     * The quote contact from config/seo.php, cleaned: a valid e-mail and the
     * WhatsApp number as digits only (the form wa.me links need), or null.
     *
     * @return array{name: string, email: string|null, whatsapp: string|null}
     */
    public static function contact(): array
    {
        $c = config('seo.contact', []);
        $email = trim((string) ($c['email'] ?? ''));
        $digits = preg_replace('/\D+/', '', (string) ($c['whatsapp'] ?? ''));

        return [
            'name' => trim((string) ($c['name'] ?? '')),
            'email' => filter_var($email, FILTER_VALIDATE_EMAIL) ? $email : null,
            'whatsapp' => strlen($digits) >= 8 && strlen($digits) <= 15 ? $digits : null,
        ];
    }
}
