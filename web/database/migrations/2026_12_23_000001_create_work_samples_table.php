<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    /**
     * Work samples for the WhatsApp assistant (docs/whatsapp-assistant.md):
     * Pastory's flyers, logos, social posts and videos, sent as photos and
     * videos to a customer who picks a kind of design or asks to see examples.
     * The files live in storage/app/private/work-samples (the web_storage
     * volume); WhatsApp fetches each one from /media/work/{id}-{hash}.{ext}.
     */
    public function up(): void
    {
        Schema::create('work_samples', function (Blueprint $table) {
            $table->id();
            // A brand_need option: logo, flyers, social, motion or kit.
            $table->string('group', 16);
            // image or video
            $table->string('kind', 8);
            // The file in the work-samples folder of the private disk, named by its SHA-256.
            $table->string('path', 120);
            // The file's name on Pastory's computer, to recognise it in the admin.
            $table->string('name', 200);
            $table->string('mime', 32);
            $table->unsignedInteger('bytes');
            $table->char('sha256', 64)->unique();
            $table->string('caption_en', 900)->nullable();
            $table->string('caption_sw', 900)->nullable();
            $table->unsignedInteger('position')->default(0);
            $table->boolean('visible')->default(true);
            // WhatsApp could not fetch or show the file: not sent again until Pastory clears it.
            $table->string('last_error', 300)->nullable();
            $table->timestamp('last_failed_at')->nullable();
            $table->timestamps();
            $table->index(['group', 'visible', 'position']);
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('work_samples');
    }
};
