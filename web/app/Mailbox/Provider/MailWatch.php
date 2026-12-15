<?php

namespace App\Mailbox\Provider;

/**
 * An open line to one folder that says when it changes: IMAP IDLE on real
 * servers, so new mail is read the moment it lands instead of on the next
 * scheduled read. App\Mailbox\Idler keeps one per inbox.
 */
interface MailWatch
{
    /** The socket to wait on with stream_select, or null when the watch is asked on every tick. */
    public function stream();

    /**
     * What happened since the last call, never waiting: 'new' (mail arrived),
     * 'changed' (flags or deletions elsewhere), 'closed' (open it again).
     *
     * @return list<string>
     */
    public function changes(): array;

    /**
     * Ends IDLE and starts it again, as servers drop an IDLE after about 30
     * minutes; doubles as a check that the line still works.
     *
     * @return list<string> changes seen meanwhile
     */
    public function renew(): array;

    public function close(): void;
}
