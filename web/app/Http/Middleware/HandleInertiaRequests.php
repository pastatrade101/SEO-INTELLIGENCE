<?php

namespace App\Http\Middleware;

use App\Mailbox\Reader;
use App\Models\Review;
use App\Services\AppSettings;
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
                'keep_hours' => app(AppSettings::class)->keepHours(),
            ],
            // Only for a signed-in admin: the admin menu and who is signed in.
            'admin' => fn () => $request->user()?->is_admin ? [
                'email' => $request->user()->email,
                'dashboard' => route('admin.dashboard'),
                'checks' => route('admin.checks.index'),
                'quotes' => route('admin.quotes.index'),
                'whatsapp' => route('admin.whatsapp.index'),
                'work' => route('admin.work.index'),
                'reviews' => route('admin.reviews.index'),
                // Reviews waiting to be published, for the menu badge.
                'reviews_waiting' => Review::query()->where('status', 'submitted')->count(),
                'settings' => route('admin.settings.edit'),
                'sites' => route('admin.sites.index'),
                'clients' => route('admin.clients.index'),
                'incidents' => route('admin.incidents.index'),
                'plans' => route('admin.plans.index'),
                'renewals' => route('admin.renewals.index'),
                'reports' => route('admin.reports.index'),
                'mail' => route('admin.mail.index'),
                'mailboxes' => route('admin.mail.accounts.index'),
                // Unread conversations in the inboxes, for the menu badge.
                'mail_unread' => Reader::unreadCount(),
                'logout' => route('admin.logout'),
            ] : null,
            'contact' => self::contact(),
            'chat' => self::chat(),
            'quote' => [
                'email_ready' => app(QuoteMailer::class)->configured(),
                'reply_time' => (string) config('seo.quote.reply_time'),
            ],
            'flash' => [
                'quote_sent' => fn () => $request->session()->get('quote_sent'),
                'expired' => fn () => $request->session()->get('expired'),
                // What an admin action just did, e.g. "Stopped the check of example.com."
                'notice' => fn () => $request->session()->get('notice'),
            ],
        ];
    }

    /**
     * The quote contact from config/seo.php, cleaned: a valid e-mail and the
     * WhatsApp number as digits only (the form wa.me links need), or null.
     *
     * @return array{name: string, email: string|null, whatsapp: string|null}
     */
    /**
     * The floating WhatsApp button on the public pages: the business number
     * the WhatsApp assistant answers, with a first message ready (null when
     * SEO_CHAT_WHATSAPP is not set). "SEO" in the message takes the chat
     * straight to the SEO questions.
     *
     * @return array{href: string, phone: string}|null
     */
    public static function chat(): ?array
    {
        $digits = preg_replace('/\D+/', '', (string) config('seo.contact.chat'));
        if (str_starts_with($digits, '0') && strlen($digits) === 10) {
            $digits = '255'.substr($digits, 1);
        }
        if (strlen($digits) < 8 || strlen($digits) > 15) {
            return null;
        }
        $phone = preg_match('/^255(\d{3})(\d{3})(\d{3})$/', $digits, $m) ? "+255 {$m[1]} {$m[2]} {$m[3]}" : "+{$digits}";

        return [
            'href' => "https://wa.me/{$digits}?text=".rawurlencode((string) config('seo.contact.chat_text')),
            'phone' => $phone,
        ];
    }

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
