<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

/*
 * The portal's mail module (Admin → Mail and the Makutano Sites phone app),
 * modelled on Zamunda's and Amani's. Step 1 reads the business's own
 * mailboxes over IMAP; sending (SMTP) comes in step 2, so the SMTP columns
 * are here already.
 *
 * - mail_accounts: one row per mailbox. `secret` is the sealed password
 *   (AES-256-GCM with MAILBOX_SECRET_KEY, the account id bound in); it is
 *   never sent to a browser, the phone, a log or a push.
 * - mail_folders: the mailbox's folders with how far each has been read.
 * - mail_threads: conversations, built from Message-ID / In-Reply-To /
 *   References only. kind "test" holds the weekly SITE MONITOR TEST mail.
 * - mail_messages: one row per message (one message in two folders is one
 *   row); mail_locations says where it sits on the server (folder + UID).
 * - mail_refs: each message's In-Reply-To and References, for threading.
 * - mail_attachments: names and sizes only; the bytes stay on the server.
 * - mail_actions: changes made here waiting to be written to the server.
 * - app_tokens: the phone app's sign-ins (SHA-256 of the token only).
 */
return new class extends Migration
{
    private const TABLES = [
        'mail_accounts', 'mail_folders', 'mail_threads', 'mail_messages', 'mail_locations',
        'mail_refs', 'mail_attachments', 'mail_actions', 'app_tokens',
    ];

    public function up(): void
    {
        Schema::create('mail_accounts', function (Blueprint $table) {
            $table->id();
            $table->string('display_name', 120);
            $table->string('email_address', 254)->unique();
            $table->string('username', 254);
            $table->string('imap_host', 253);
            $table->unsignedInteger('imap_port');
            $table->string('imap_security', 10);
            $table->string('smtp_host', 253)->nullable();
            $table->unsignedInteger('smtp_port')->nullable();
            $table->string('smtp_security', 10)->nullable();
            $table->text('secret')->nullable();
            $table->unsignedInteger('sync_days')->nullable();
            $table->string('status', 12)->default('pending');
            $table->string('last_error', 500)->nullable();
            $table->timestamp('last_error_at')->nullable();
            $table->timestamp('last_synced_at')->nullable();
            $table->timestamp('next_sync_at')->nullable();
            $table->timestamp('sync_lease_until')->nullable();
            $table->unsignedSmallInteger('failures')->default(0);
            $table->boolean('is_default')->default(false);
            $table->text('signature_text')->nullable();
            $table->timestamps();
            $table->index(['status', 'next_sync_at']);
        });

        Schema::create('mail_folders', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_account_id')->constrained()->cascadeOnDelete();
            $table->string('path', 500);
            $table->string('name', 200);
            $table->string('delimiter', 4)->nullable();
            $table->string('special_use', 10)->nullable();
            $table->unsignedBigInteger('uidvalidity')->nullable();
            $table->unsignedBigInteger('last_uid')->default(0);
            $table->boolean('backfill_done')->default(false);
            $table->timestamp('synced_at')->nullable();
            $table->timestamps();
            $table->unique(['mail_account_id', 'path']);
        });

        Schema::create('mail_threads', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_account_id')->constrained()->cascadeOnDelete();
            $table->string('kind', 8)->default('mail');
            $table->string('subject', 500)->default('');
            $table->string('snippet', 300)->default('');
            $table->json('participants')->nullable();
            $table->unsignedInteger('message_count')->default(0);
            $table->unsignedInteger('unread_count')->default(0);
            $table->boolean('flagged')->default(false);
            $table->boolean('has_attachments')->default(false);
            $table->timestamp('last_message_at')->nullable();
            $table->string('status', 8)->default('open');
            $table->timestamps();
            $table->index(['mail_account_id', 'last_message_at']);
            $table->index('last_message_at');
        });

        Schema::create('mail_messages', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_account_id')->constrained()->cascadeOnDelete();
            $table->foreignId('mail_thread_id')->constrained()->cascadeOnDelete();
            $table->string('message_key', 255);
            $table->string('in_reply_to', 255)->nullable();
            $table->string('from_name', 200)->default('');
            $table->string('from_address', 254)->default('');
            $table->json('to_list')->nullable();
            $table->json('cc_list')->nullable();
            $table->json('bcc_list')->nullable();
            $table->json('reply_to_list')->nullable();
            $table->string('subject', 500)->default('');
            $table->string('snippet', 300)->default('');
            $table->timestamp('sent_at')->nullable();
            $table->timestamp('received_at');
            $table->text('body_text')->nullable();
            $table->text('body_html')->nullable();
            $table->unsignedInteger('remote_images')->default(0);
            $table->boolean('seen')->default(false);
            $table->boolean('flagged')->default(false);
            $table->boolean('answered')->default(false);
            $table->boolean('draft')->default(false);
            $table->boolean('outbound')->default(false);
            $table->boolean('automatic')->default(false);
            $table->boolean('monitor_test')->default(false);
            $table->boolean('has_attachments')->default(false);
            $table->unsignedInteger('size_bytes')->default(0);
            $table->timestamp('pending_until')->nullable();
            $table->timestamps();
            $table->unique(['mail_account_id', 'message_key']);
            $table->index(['mail_thread_id', 'received_at']);
        });

        Schema::create('mail_locations', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_message_id')->constrained()->cascadeOnDelete();
            $table->foreignId('mail_folder_id')->constrained()->cascadeOnDelete();
            // Null while a move made here waits to be written to the server.
            $table->unsignedBigInteger('uid')->nullable();
            $table->timestamps();
            $table->unique(['mail_folder_id', 'uid']);
            $table->index('mail_message_id');
        });

        Schema::create('mail_refs', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_account_id')->constrained()->cascadeOnDelete();
            $table->foreignId('mail_message_id')->constrained()->cascadeOnDelete();
            $table->string('ref_key', 255);
            $table->index(['mail_account_id', 'ref_key']);
            $table->index('mail_message_id');
        });

        Schema::create('mail_attachments', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_message_id')->constrained()->cascadeOnDelete();
            $table->unsignedSmallInteger('part');
            $table->string('filename', 255);
            $table->string('content_type', 120);
            $table->unsignedInteger('size_bytes')->default(0);
            $table->boolean('inline')->default(false);
            $table->index('mail_message_id');
        });

        Schema::create('mail_actions', function (Blueprint $table) {
            $table->id();
            $table->foreignId('mail_account_id')->constrained()->cascadeOnDelete();
            $table->foreignId('mail_folder_id')->constrained()->cascadeOnDelete();
            $table->foreignId('mail_message_id')->nullable()->constrained()->nullOnDelete();
            $table->unsignedBigInteger('uid');
            $table->string('action', 12);
            $table->foreignId('target_folder_id')->nullable()->constrained('mail_folders')->cascadeOnDelete();
            $table->string('status', 8)->default('pending');
            $table->unsignedSmallInteger('attempts')->default(0);
            $table->string('error', 300)->nullable();
            $table->timestamps();
            $table->index(['mail_account_id', 'status']);
        });

        Schema::create('app_tokens', function (Blueprint $table) {
            $table->id();
            $table->foreignId('user_id')->constrained()->cascadeOnDelete();
            $table->char('token_hash', 64)->unique();
            $table->string('name', 100)->nullable();
            $table->timestamp('last_used_at')->nullable();
            $table->timestamp('expires_at');
            $table->timestamps();
        });

        // On the server's Supabase: the API roles must never read mail. PostgREST does not expose
        // this schema, and these tables are closed to anon/authenticated as well. Row-level security
        // without policies blocks everyone except the owner (this app).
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
                      execute format('revoke all on mail_accounts, mail_folders, mail_threads, mail_messages, mail_locations, mail_refs, mail_attachments, mail_actions, app_tokens from %I', r);
                    end if;
                  end loop;
                end $$;
                SQL);
        }
    }

    public function down(): void
    {
        foreach (array_reverse(self::TABLES) as $t) {
            Schema::dropIfExists($t);
        }
    }
};
