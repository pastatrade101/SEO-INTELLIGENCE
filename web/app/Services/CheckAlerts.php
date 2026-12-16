<?php

namespace App\Services;

use App\Mailbox\Push;
use App\Models\CheckLog;
use App\Models\Scan;

use function Illuminate\Support\defer;

/**
 * A check started on the public page: logged for the owner (site address,
 * what brings the visitor, how it ends) and announced on the owner's phone
 * (and, when set up, their WhatsApp) after the visitor's page has been answered.
 */
class CheckAlerts
{
    public function __construct(private readonly Push $push, private readonly WhatsAppAlerts $whatsapp) {}

    public function started(Scan $scan, bool $again = false, bool $javascript = false): CheckLog
    {
        $log = CheckLog::create([
            'scan_id' => $scan->id,
            'url' => $scan->url,
            'host' => $scan->host,
            'intent' => $scan->intent,
            'max_pages' => $scan->max_pages,
            'javascript' => $javascript,
            'again' => $again,
            'status' => $scan->status,
        ]);
        defer(function () use ($log) {
            $this->push->newCheck($log);
            $this->whatsapp->check($log);
        });

        return $log;
    }
}
