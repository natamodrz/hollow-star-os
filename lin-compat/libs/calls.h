/* The functions that programs for Linux can call here, by number: the libraries in this folder send
 * them, `src/graphics.c` answers. A new one goes to the end of OWN_CALLS, so that older
 * libraries still work. */
#ifndef CALLS_H
#define CALLS_H

/* Number of the system call. Linux has none of this size. */
#define GRAPHICS_CALL 0x48530000

/* The registers and the stack of the caller, as the System V ABI gives arguments. */
struct call_values {
    long whole[6];
    long *stack;
    long pad;
    double real[8];
};

#define CL_CALLS(X) \
    X(clBuildProgram) X(clCompileProgram) X(clCreateBuffer) X(clCreateCommandQueue) \
    X(clCreateContext) X(clCreateContextFromType) X(clCreateImage) X(clCreateImage2D) \
    X(clCreateKernel) X(clCreateKernelsInProgram) X(clCreateProgramWithBinary) \
    X(clCreateProgramWithBuiltInKernels) X(clCreateProgramWithSource) X(clCreateSampler) \
    X(clCreateSubBuffer) X(clCreateSubDevices) X(clCreateUserEvent) X(clEnqueueBarrier) \
    X(clEnqueueBarrierWithWaitList) X(clEnqueueCopyBuffer) X(clEnqueueCopyBufferRect) \
    X(clEnqueueFillBuffer) X(clEnqueueMapBuffer) X(clEnqueueMarker) X(clEnqueueMarkerWithWaitList) \
    X(clEnqueueMigrateMemObjects) X(clEnqueueNDRangeKernel) X(clEnqueueNativeKernel) \
    X(clEnqueueReadBuffer) X(clEnqueueReadBufferRect) X(clEnqueueTask) X(clEnqueueUnmapMemObject) \
    X(clEnqueueWaitForEvents) X(clEnqueueWriteBuffer) X(clEnqueueWriteBufferRect) X(clFinish) \
    X(clFlush) X(clGetCommandQueueInfo) X(clGetContextInfo) X(clGetDeviceIDs) X(clGetDeviceInfo) \
    X(clGetEventInfo) X(clGetEventProfilingInfo) X(clGetKernelArgInfo) X(clGetKernelInfo) \
    X(clGetKernelWorkGroupInfo) X(clGetMemObjectInfo) X(clGetPlatformIDs) X(clGetPlatformInfo) \
    X(clGetProgramBuildInfo) X(clGetProgramInfo) X(clGetSupportedImageFormats) X(clLinkProgram) \
    X(clReleaseCommandQueue) X(clReleaseContext) X(clReleaseDevice) X(clReleaseEvent) \
    X(clReleaseKernel) X(clReleaseMemObject) X(clReleaseProgram) X(clReleaseSampler) \
    X(clRetainCommandQueue) X(clRetainContext) X(clRetainDevice) X(clRetainEvent) X(clRetainKernel) \
    X(clRetainMemObject) X(clRetainProgram) X(clRetainSampler) X(clSetEventCallback) \
    X(clSetKernelArg) X(clSetMemObjectDestructorCallback) X(clSetUserEventStatus) \
    X(clUnloadCompiler) X(clUnloadPlatformCompiler) X(clWaitForEvents)

#define GL_CALLS(X) \
    X(glActiveTexture) X(glAttachShader) X(glBindAttribLocation) X(glBindBuffer) \
    X(glBindFramebuffer) X(glBindRenderbuffer) X(glBindTexture) X(glBindVertexArrayOES) \
    X(glBlendColor) X(glBlendEquation) X(glBlendEquationSeparate) X(glBlendFunc) \
    X(glBlendFuncSeparate) X(glBufferData) X(glBufferSubData) X(glCheckFramebufferStatus) X(glClear) \
    X(glClearColor) X(glClearDepthf) X(glClearStencil) X(glColorMask) X(glCompileShader) \
    X(glCompressedTexImage2D) X(glCompressedTexSubImage2D) X(glCopyTexImage2D) \
    X(glCopyTexSubImage2D) X(glCreateProgram) X(glCreateShader) X(glCullFace) X(glDeleteBuffers) \
    X(glDeleteFramebuffers) X(glDeleteProgram) X(glDeleteRenderbuffers) X(glDeleteShader) \
    X(glDeleteTextures) X(glDeleteVertexArraysOES) X(glDepthFunc) X(glDepthMask) X(glDepthRangef) \
    X(glDetachShader) X(glDisable) X(glDisableVertexAttribArray) X(glDrawArrays) X(glDrawElements) \
    X(glEnable) X(glEnableVertexAttribArray) X(glFinish) X(glFlush) X(glFramebufferRenderbuffer) \
    X(glFramebufferTexture2D) X(glFrontFace) X(glGenBuffers) X(glGenFramebuffers) \
    X(glGenRenderbuffers) X(glGenTextures) X(glGenVertexArraysOES) X(glGenerateMipmap) \
    X(glGetActiveAttrib) X(glGetActiveUniform) X(glGetAttachedShaders) X(glGetAttribLocation) \
    X(glGetBooleanv) X(glGetBufferParameteriv) X(glGetError) X(glGetFloatv) \
    X(glGetFramebufferAttachmentParameteriv) X(glGetIntegerv) X(glGetProgramInfoLog) \
    X(glGetProgramiv) X(glGetRenderbufferParameteriv) X(glGetShaderInfoLog) \
    X(glGetShaderPrecisionFormat) X(glGetShaderSource) X(glGetShaderiv) X(glGetString) \
    X(glGetTexParameterfv) X(glGetTexParameteriv) X(glGetUniformLocation) X(glGetUniformfv) \
    X(glGetUniformiv) X(glGetVertexAttribPointerv) X(glGetVertexAttribfv) X(glGetVertexAttribiv) \
    X(glHint) X(glIsBuffer) X(glIsEnabled) X(glIsFramebuffer) X(glIsProgram) X(glIsRenderbuffer) \
    X(glIsShader) X(glIsTexture) X(glIsVertexArrayOES) X(glLineWidth) X(glLinkProgram) \
    X(glPixelStorei) X(glPolygonOffset) X(glReadPixels) X(glReleaseShaderCompiler) \
    X(glRenderbufferStorage) X(glSampleCoverage) X(glScissor) X(glShaderBinary) X(glShaderSource) \
    X(glStencilFunc) X(glStencilFuncSeparate) X(glStencilMask) X(glStencilMaskSeparate) \
    X(glStencilOp) X(glStencilOpSeparate) X(glTexImage2D) X(glTexParameterf) X(glTexParameterfv) \
    X(glTexParameteri) X(glTexParameteriv) X(glTexSubImage2D) X(glUniform1f) X(glUniform1fv) \
    X(glUniform1i) X(glUniform1iv) X(glUniform2f) X(glUniform2fv) X(glUniform2i) X(glUniform2iv) \
    X(glUniform3f) X(glUniform3fv) X(glUniform3i) X(glUniform3iv) X(glUniform4f) X(glUniform4fv) \
    X(glUniform4i) X(glUniform4iv) X(glUniformMatrix2fv) X(glUniformMatrix3fv) X(glUniformMatrix4fv) \
    X(glUseProgram) X(glValidateProgram) X(glVertexAttrib1f) X(glVertexAttrib1fv) \
    X(glVertexAttrib2f) X(glVertexAttrib2fv) X(glVertexAttrib3f) X(glVertexAttrib3fv) \
    X(glVertexAttrib4f) X(glVertexAttrib4fv) X(glVertexAttribPointer) X(glViewport)

/* For libEGL and the driver of Vulkan. */
#define OWN_CALLS(X) \
    X(delta_gl2_set_framebuffer) X(delta_gl2_finish) X(delta_gl2_reset) \
    X(delta_vulkan_open) X(delta_vulkan_say) X(delta_vulkan_region) X(delta_vulkan_arena) \
    X(delta_vulkan_copy) X(delta_vulkan_wait)

enum {
#define X(name) CALL_##name,
    CL_CALLS(X) GL_CALLS(X) OWN_CALLS(X)
#undef X
    CALL_COUNT
};

#endif
