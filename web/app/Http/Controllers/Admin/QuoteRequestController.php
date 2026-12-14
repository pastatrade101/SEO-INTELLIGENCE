<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\QuoteRequest;
use App\Support\AdminRows;
use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/** Quote requests from results pages, with whether their e-mail went out. */
class QuoteRequestController extends Controller
{
    public const DELIVERY = ['sent', 'failed', 'not_configured'];

    public function index(Request $request): InertiaResponse
    {
        $filters = $request->validate(['delivery' => ['nullable', 'in:'.implode(',', self::DELIVERY)]]);
        $page = QuoteRequest::query()
            ->with('scan')
            ->when($filters['delivery'] ?? null, fn ($q, $delivery) => $q->where('delivery', $delivery))
            ->latest()
            ->orderByDesc('id')
            ->paginate(25)
            ->withQueryString();

        return Inertia::render('Admin/Quotes', [
            'quotes' => [
                'rows' => $page->getCollection()->map(AdminRows::quote(...))->all(),
                'total' => $page->total(),
                'from' => $page->firstItem(),
                'to' => $page->lastItem(),
                'prev' => $page->previousPageUrl(),
                'next' => $page->nextPageUrl(),
            ],
            'filters' => ['delivery' => $filters['delivery'] ?? ''],
            'counts' => QuoteRequest::query()->selectRaw('delivery, count(*) as n')->groupBy('delivery')->pluck('n', 'delivery'),
        ]);
    }
}
