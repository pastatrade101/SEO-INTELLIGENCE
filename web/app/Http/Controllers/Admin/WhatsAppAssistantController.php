<?php

namespace App\Http\Controllers\Admin;

use App\Assistant\Leads;
use App\Assistant\Script;
use App\Connect\Connect;
use App\Http\Controllers\Controller;
use App\Models\ConnectWebhook;
use App\Models\WhatsAppBotEvent;
use App\Models\WhatsAppBotMessage;
use App\Models\WhatsAppBotSession;
use App\Models\WorkSample;
use App\Services\WhatsAppAlerts;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/**
 * The WhatsApp assistant in the admin (docs/whatsapp-assistant.md): every
 * chat it had with what the customer chose, how the last 30 days converted,
 * where unfinished chats stopped, and whether everything it needs is set up.
 * Chats a person already had before the assistant came in are left out.
 */
class WhatsAppAssistantController extends Controller
{
    public const FILTERS = ['all', 'requests', 'person', 'unfinished', 'active', 'stopped'];

    public function index(Request $request, Leads $leads, Script $script, Connect $connect, WhatsAppAlerts $alerts): InertiaResponse
    {
        $filters = $request->validate([
            'show' => ['nullable', 'in:'.implode(',', self::FILTERS)],
            'lead' => ['nullable', 'integer', 'min:1'],
        ]);
        $show = $filters['show'] ?? 'all';
        $lead = $filters['lead'] ?? null;

        $page = self::chats()
            ->with('scan')
            ->when($lead !== null, fn (Builder $q) => $q->whereKey($lead))
            ->when($lead === null, fn (Builder $q) => match ($show) {
                'requests' => $q->where('status', 'submitted'),
                'person' => $q->where('status', 'human'),
                'unfinished' => $q->where('status', 'abandoned'),
                'active' => $q->where('status', 'active'),
                'stopped' => $q->where('status', 'stopped'),
                default => $q,
            })
            ->latest('id')
            ->paginate(25)
            ->withQueryString();

        $recent = self::chats()->where('created_at', '>=', now()->subDays(30))->get(['id', 'status', 'step', 'score', 'answers', 'ended_reason']);
        $requests = $recent->where('status', 'submitted');
        $stoppedAt = $recent->where('status', 'abandoned')->countBy(fn ($s) => $leads->stepLabel($s->step) ?? 'the start')->sortDesc();
        $services = $recent->countBy(fn ($s) => is_string($s->answers['service'] ?? null) ? $script->serviceTitle('en', $s->answers['service']) : 'Did not choose')->sortDesc();
        $webhook = ConnectWebhook::query()->latest('id')->first();
        $failed = WhatsAppBotMessage::query()->where('status', 'failed')->where('created_at', '>=', now()->subDays(7));

        return Inertia::render('Admin/WhatsApp', [
            'chats' => [
                'rows' => $page->getCollection()->map(fn (WhatsAppBotSession $s) => $this->row($s, $leads, $script))->all(),
                'total' => $page->total(),
                'from' => $page->firstItem(),
                'to' => $page->lastItem(),
                'prev' => $page->previousPageUrl(),
                'next' => $page->nextPageUrl(),
            ],
            'filters' => ['show' => $show, 'lead' => $lead],
            'stats' => [
                'chats' => $recent->count(),
                'requests' => $requests->count(),
                'hot' => $requests->where('score', 'hot')->count(),
                'person' => $recent->where('status', 'human')->count(),
                'unfinished' => $recent->where('status', 'abandoned')->count(),
                'active' => $recent->where('status', 'active')->count(),
                'stopped_at' => $stoppedAt->map(fn ($n, $label) => ['label' => $label, 'count' => $n])->values()->all(),
                'services' => $services->map(fn ($n, $label) => ['label' => $label, 'count' => $n])->values()->all(),
            ],
            'work' => [
                'url' => route('admin.work.index'),
                'count' => WorkSample::query()->where('visible', true)->count(),
                'failing' => WorkSample::query()->whereNotNull('last_failed_at')->count(),
            ],
            'setup' => [
                'on' => (bool) config('whatsapp_assistant.on'),
                'connect' => $connect->configured(),
                'inbox' => $connect->whatsappOn(),
                'webhook' => $webhook !== null || filled(config('whatsapp_assistant.webhook_secret')),
                'webhook_since' => $webhook?->created_at?->toIso8601String(),
                'last_event' => WhatsAppBotEvent::query()->max('created_at'),
                'waiting' => WhatsAppBotEvent::query()->whereNull('processed_at')->count(),
                'alerts' => $alerts->on('quote'),
                'failed' => (clone $failed)->count(),
                'last_error' => (clone $failed)->latest('id')->value('error'),
            ],
        ]);
    }

    /** Lets the assistant answer this customer again from their next message. */
    public function release(WhatsAppBotSession $session): RedirectResponse
    {
        if (in_array($session->status, ['human', 'stopped', 'submitted'], true)) {
            $session->forceFill([
                'status' => 'abandoned',
                'ended_reason' => 'released',
                'ended_at' => now(),
                'meta' => [...($session->meta ?? []), 'released' => true],
            ])->save();
        }

        return back()->with('notice', 'The assistant will answer this customer again from their next message.');
    }

    /** @return Builder<WhatsAppBotSession> */
    private static function chats(): Builder
    {
        return WhatsAppBotSession::query()->where(fn (Builder $q) => $q->whereNull('ended_reason')->orWhere('ended_reason', '!=', 'existing_chat'));
    }

    private function row(WhatsAppBotSession $s, Leads $leads, Script $script): array
    {
        $name = $s->answer('name') ?: $s->contact_name;

        return [
            'id' => $s->id,
            'created_at' => $s->created_at?->toIso8601String(),
            'last_at' => collect([$s->last_inbound_at, $s->last_bot_at, $s->ended_at])->filter()->max()?->toIso8601String(),
            'name' => $name ?: null,
            'profile' => $s->contact_name,
            'phone' => '+'.$s->phone,
            'wa' => 'https://wa.me/'.$s->phone,
            'language' => $s->language === 'sw' ? 'Kiswahili' : 'English',
            'status' => $s->status,
            'reason' => $s->ended_reason,
            'step' => $s->status === 'active' || $s->status === 'abandoned' ? $leads->stepLabel($s->step) : null,
            'score' => $s->score,
            'answers' => array_map(fn ($r) => ['label' => $r[1], 'value' => $r[2]], array_values(array_filter($script->summary($s, 'en'), fn ($r) => $r[0] !== 'name'))),
            'messages' => $s->bot_messages,
            'quote' => $s->quote_request_id !== null ? route('admin.quotes.index') : null,
            'report' => $s->scan ? route('scans.results', $s->scan) : null,
            'can_release' => in_array($s->status, ['human', 'stopped', 'submitted'], true),
            'release' => route('admin.whatsapp.release', $s),
        ];
    }
}
