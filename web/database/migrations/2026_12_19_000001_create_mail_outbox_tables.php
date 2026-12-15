<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

/**
 * Mail module step 2: sending. mail_outbox holds drafts and messages on
 * their way (queued → sending → sent, or failed / cancelled); mail_uploads
 * the files attached while writing. See docs/mail-module.md.
 */
return new class extends Migration
{
    private const TABLES = ['mail_uploads', 'mail_outbox'];

    public function up(): void
    {
        Schema::create('mail_uploads', function (Blueprint $table) {
            $table->id();
            $table->foreignId('user_id')->constrained()->cascadeOnDelete();
            $table->string('filename', 255);
            $table->string('content_type', 150);
            $table->unsignedBigInteger('size_bytes');
            // Under storage/app/mail-uploads; a random name, never the person's file name.
            $table->string('path', 100)->unique();
            $table->timestamps();
            $table->index('created_at');
        });

        Schema::create('mail_outbox', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_account_id')->constrained()->cascadeOnDelete();
            $table->foreignId('user_id')->nullable()->constrained()->nullOnDelete();
            // One per compose screen: a retried request finds the same row, never a second message.
            $table->string('idempotency_key', 100)->unique();
            // Fixed when the row is made, so the Sent copy and replies always match what went out.
            $table->string('rfc_message_id', 255)->unique();
            $table->string('mode', 10)->default('new');
            $table->foreignId('mail_thread_id')->nullable()->constrained()->nullOnDelete();
            $table->foreignId('reply_to_message_id')->nullable()->constrained('mail_messages')->nullOnDelete();
            $table->text('in_reply_to')->nullable();
            $table->text('references')->nullable();
            $table->json('to_list');
            $table->json('cc_list');
            $table->json('bcc_list');
            $table->string('subject', 500)->default('');
            $table->text('body_text');
            $table->json('upload_ids');
            $table->json('forward_attachment_ids');
            // draft, queued, sending, sent, failed, cancelled
            $table->string('status', 10)->default('draft');
            // Undo send: a queued message waits until then.
            $table->timestamp('send_after')->nullable();
            $table->timestamp('next_attempt_at')->nullable();
            $table->timestamp('lease_until')->nullable();
            $table->unsignedSmallInteger('attempts')->default(0);
            $table->text('error')->nullable();
            $table->boolean('maybe_sent')->default(false);
            $table->string('smtp_response', 500)->nullable();
            $table->timestamp('sent_at')->nullable();
            // The sent message as the portal shows it, before the mailbox's own copy is read back.
            $table->foreignId('mail_message_id')->nullable()->constrained('mail_messages')->nullOnDelete();
            // The copy in Sent: pending (to save), saved, server (the server kept one itself), none (no Sent folder), failed.
            $table->string('copy_state', 10)->nullable();
            $table->unsignedSmallInteger('copy_attempts')->default(0);
            $table->boolean('saved_to_sent')->default(false);
            // A draft's copy in the mailbox's Drafts folder: its Message-ID, and whether it needs saving again.
            $table->string('draft_key', 255)->nullable();
            $table->boolean('draft_dirty')->default(false);
            $table->timestamp('draft_retry_at')->nullable();
            $table->timestamps();
            $table->index(['status', 'send_after']);
            $table->index(['mail_thread_id', 'status']);
            $table->index(['user_id', 'status']);
            $table->index('draft_key');
        });

        if (DB::getDriverName() === 'pgsql') {
            foreach (self::TABLES as $t) {
                DB::statement("alter table {$t} enable row level security");
            }
            DB::statement(<<<'SQL'
                do $$
                declare r text;
                begin
                  foreach r in array array['anon', 'authenticated'] loop
                    if exists (select 1 from pg_roles where rolname = r) then
                      execute format('revoke all on mail_uploads, mail_outbox from %I', r);
                    end if;
                  end loop;
                end $$;
                SQL);
        }

        // Mailboxes connected before sending existed: Hostinger's own outgoing
        // server, as the Hostinger preset fills it for new ones.
        DB::table('mail_accounts')->whereNull('smtp_host')->where('imap_host', 'imap.hostinger.com')
            ->update(['smtp_host' => 'smtp.hostinger.com', 'smtp_port' => 465, 'smtp_security' => 'ssl']);
    }

    public function down(): void
    {
        foreach (array_reverse(self::TABLES) as $t) {
            Schema::dropIfExists($t);
        }
    }
};
