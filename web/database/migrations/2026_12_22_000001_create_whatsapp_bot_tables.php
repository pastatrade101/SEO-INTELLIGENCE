<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    /**
     * The WhatsApp assistant (docs/whatsapp-assistant.md): one session per chat,
     * every event Makutano Connect delivered (kept once, processed in order),
     * the assistant's outbox (so a reply from a person is told apart), and the
     * signing secret of the portal's Connect webhook.
     * WhatsApp requests also land in quote_requests, marked by their source.
     */
    public function up(): void
    {
        Schema::create('whatsapp_bot_sessions', function (Blueprint $table) {
            $table->id();
            // Connect's conversation id (a UUID) and the customer's number, 255…
            $table->uuid('conversation_id');
            $table->string('phone', 32);
            $table->string('contact_name')->nullable();
            $table->string('language', 2)->default('en');
            // active, submitted, human (a person took over or was asked for), stopped, abandoned
            $table->string('status', 16)->default('active');
            $table->string('step', 40);
            $table->json('answers');
            // hot, warm or cold, from how soon they need it
            $table->string('score', 8)->nullable();
            $table->unsignedSmallInteger('retries')->default(0);
            $table->unsignedSmallInteger('bot_messages')->default(0);
            // Small flags: the field being changed, whether the after-request note went out.
            $table->json('meta')->nullable();
            $table->string('ended_reason', 40)->nullable();
            $table->foreignUlid('scan_id')->nullable()->constrained()->nullOnDelete();
            $table->unsignedBigInteger('quote_request_id')->nullable();
            $table->timestamp('last_inbound_at')->nullable();
            $table->timestamp('last_bot_at')->nullable();
            $table->timestamp('reminded_at')->nullable();
            $table->timestamp('ended_at')->nullable();
            $table->timestamps();
            $table->index(['conversation_id', 'created_at']);
            $table->index(['status', 'last_bot_at']);
        });

        Schema::create('whatsapp_bot_events', function (Blueprint $table) {
            $table->id();
            // Connect's event id (evt_…): a redelivery is recognised by it.
            $table->string('event_id', 80)->unique();
            $table->string('event', 40);
            $table->uuid('conversation_id')->nullable();
            $table->json('data');
            $table->timestamp('occurred_at')->nullable();
            $table->unsignedSmallInteger('attempts')->default(0);
            $table->timestamp('processed_at')->nullable();
            $table->string('error', 300)->nullable();
            $table->timestamps();
            $table->index(['conversation_id', 'processed_at']);
            $table->index(['processed_at', 'created_at']);
        });

        // The assistant's outbox: every message it sends, in order, with the id
        // WhatsApp gave it. A message in a chat that is not in here was written
        // by a person, and the assistant steps aside.
        Schema::create('whatsapp_bot_messages', function (Blueprint $table) {
            $table->id();
            $table->foreignId('session_id')->constrained('whatsapp_bot_sessions')->cascadeOnDelete();
            $table->uuid('conversation_id');
            $table->string('to', 32);
            $table->string('kind', 24);
            $table->json('payload');
            $table->string('idempotency_key', 120)->unique();
            // pending, sending, sent or failed
            $table->string('status', 12)->default('pending');
            $table->unsignedSmallInteger('attempts')->default(0);
            $table->string('wa_message_id', 191)->nullable()->unique();
            $table->string('error', 300)->nullable();
            $table->timestamp('sent_at')->nullable();
            $table->timestamps();
            $table->index(['conversation_id', 'status']);
            $table->index(['status', 'created_at']);
        });

        Schema::create('connect_webhooks', function (Blueprint $table) {
            $table->id();
            $table->string('endpoint_id', 80);
            $table->string('url');
            // Encrypted with the app key; never shown again after it is set.
            $table->text('secret');
            $table->timestamps();
        });

        Schema::table('quote_requests', function (Blueprint $table) {
            // check (a results page) or whatsapp (the WhatsApp assistant)
            $table->string('source', 16)->default('check');
            $table->unsignedBigInteger('whatsapp_session_id')->nullable()->unique();
            $table->string('email')->nullable()->change();
            $table->string('host')->nullable()->change();
        });
    }

    public function down(): void
    {
        Schema::table('quote_requests', function (Blueprint $table) {
            $table->dropUnique(['whatsapp_session_id']);
            $table->dropColumn(['source', 'whatsapp_session_id']);
        });
        Schema::dropIfExists('connect_webhooks');
        Schema::dropIfExists('whatsapp_bot_messages');
        Schema::dropIfExists('whatsapp_bot_events');
        Schema::dropIfExists('whatsapp_bot_sessions');
    }
};
