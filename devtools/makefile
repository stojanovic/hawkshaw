MAKEFILE_DIR := $(dir $(abspath $(lastword $(MAKEFILE_LIST))))
PROJECT_DIR  := $(abspath $(MAKEFILE_DIR)/../)

DOCKER_IMAGE_NAME ?= hawkshaw
DOCKER_PLATFORM   ?= linux/arm64
DOCKER_IMAGE_DIR  ?= $(MAKEFILE_DIR)docker

PROFILE ?= dev

docker-image: $(DOCKER_IMAGE_DIR)/Dockerfile
	docker build --platform $(DOCKER_PLATFORM) -t $(DOCKER_IMAGE_NAME) $(DOCKER_IMAGE_DIR)

init: docker-image

DOCKER_CMD = docker run --rm \
	--platform $(DOCKER_PLATFORM) \
	-v $(PROJECT_DIR):/workspace \
	-w /workspace

DOCKER_ROOT_CMD = docker run \
	-u 0 \
	--platform $(DOCKER_PLATFORM) \
	-it

shell:
	$(DOCKER_CMD) \
	-e PS1="(hawkshaw:$(PROFILE)) [\t] \w/ $$ " \
	-it $(DOCKER_IMAGE_NAME)

root:
	$(DOCKER_ROOT_CMD) $(DOCKER_IMAGE_NAME)

attach:
	DOCKER_LOGIN_CONTAINER=`docker ps -f ancestor=$(DOCKER_IMAGE_NAME) -f status=running --format "{{.ID}}"` && \
	docker exec -it -w /workspace $$DOCKER_LOGIN_CONTAINER /bin/bash

.PHONY: docker-image init shell root attach
